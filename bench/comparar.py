#!/usr/bin/env python3
"""Compara o filehaul com o scp e o rsync do sistema em 127.0.0.1 e escreve docs/comparacao.md.

Sai com 1 se um arquivo chegar diferente ou se os critérios 13 e 14 de docs/objetivo.md não forem atingidos.
"""

import argparse
import datetime
import os
import platform
import re
import shutil
import signal
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

RAIZ = Path(__file__).resolve().parent.parent
BINARIO = RAIZ / "target" / "release" / "filehaul"
PORTA_DO_FILEHAUL = 4566
PORTA_DO_SSHD = 4567
FERRAMENTAS = ("filehaul", "scp", "rsync")
MIB = 1 << 20
LIMITE = 50 * MIB
# Critério 13: vazão do filehaul sobre a de cada ferramenta.
VEZES = {"scp": 1.3, "rsync": 2.0}
# Sem reaproveitar pelo menos isto depois do corte em 50%, não houve retomada.
REAPROVEITADO_MINIMO = 0.25
PRAZO = 900


class Falha(Exception):
    pass


class Bancada:
    """Pasta temporária, sshd sem privilégio e receptor do filehaul, todos encerrados na saída."""

    def __init__(self, tamanho):
        self.tamanho = tamanho
        self.processos = []

    def __enter__(self):
        base = "/private/tmp" if os.path.isdir("/private/tmp") else None
        self.pasta = Path(tempfile.mkdtemp(prefix="filehaul-", dir=base))
        try:
            self.destino = self.pasta / "destino"
            self.destino.mkdir()
            self.origem = self.pasta / "origem.bin"
            criar_origem(self.origem, self.tamanho)
            self.ambiente = dict(os.environ, FILEHAUL_HOME=str(self.pasta / "casa"))
            self.iniciar_sshd()
            self.iniciar_receptor()
        except BaseException:
            self.__exit__()
            raise
        return self

    def __exit__(self, *_):
        for processo in self.processos:
            processo.terminate()
            processo.wait()
        shutil.rmtree(self.pasta, ignore_errors=True)

    def iniciar_sshd(self):
        for chave in ("chave_do_servidor", "chave_do_cliente"):
            rodar(["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", str(self.pasta / chave)])
        shutil.copy(self.pasta / "chave_do_cliente.pub", self.pasta / "autorizadas")
        registro = self.pasta / "sshd.log"
        with registro.open("wb") as saida:
            sshd = subprocess.Popen(
                ["/usr/sbin/sshd", "-D", "-e", "-f", "/dev/null", "-p", str(PORTA_DO_SSHD),
                 "-h", str(self.pasta / "chave_do_servidor")]
                + opcoes_ssh(
                    "ListenAddress=127.0.0.1",
                    f"AuthorizedKeysFile={self.pasta / 'autorizadas'}",
                    "UsePAM=no",
                    "StrictModes=no",
                    "PidFile=none",
                    "PasswordAuthentication=no",
                    "KbdInteractiveAuthentication=no",
                    "Subsystem=sftp /usr/libexec/sftp-server",
                ),
                stderr=saida,
            )
        self.processos.append(sshd)
        esperar(lambda: b"Server listening" in registro.read_bytes(), sshd, f"o sshd na porta {PORTA_DO_SSHD}")

        # Nada da configuração ssh de quem roda entra na medição.
        self.ssh = ["-F", "/dev/null", "-i", str(self.pasta / "chave_do_cliente")] + opcoes_ssh(
            "IdentitiesOnly=yes",
            "IdentityAgent=none",
            "StrictHostKeyChecking=no",
            "UserKnownHostsFile=/dev/null",
            "BatchMode=yes",
            "LogLevel=ERROR",
        )

    def iniciar_receptor(self):
        saida = self.pasta / "receptor.log"
        with saida.open("wb") as registro:
            receptor = subprocess.Popen(
                [str(BINARIO), "receber", str(self.destino), "--escutar", f"127.0.0.1:{PORTA_DO_FILEHAUL}"],
                stdout=registro,
                stderr=subprocess.DEVNULL,
                env=self.ambiente,
            )
        self.processos.append(receptor)
        esperar(lambda: b"\n" in saida.read_bytes(), receptor, f"o receptor na porta {PORTA_DO_FILEHAUL}")
        self.bilhete = saida.read_text().splitlines()[0]

    def comando(self, ferramenta, limitado):
        origem = str(self.origem)
        alvo = f"127.0.0.1:{self.destino}/"
        if ferramenta == "filehaul":
            limite = ["--limite", str(LIMITE)] if limitado else []
            return [str(BINARIO), "enviar", self.bilhete, origem, "--conexoes", "4"] + limite
        if ferramenta == "scp":
            # O -l é em Kbit/s de 1024 bits.
            limite = ["-l", str(LIMITE * 8 // 1024)] if limitado else []
            return ["scp", "-q", "-P", str(PORTA_DO_SSHD)] + self.ssh + limite + [origem, alvo]
        # O --bwlimit é em KiB/s. --partial guarda o pedaço na queda e --append manda só o que falta.
        limite = [f"--bwlimit={LIMITE // 1024}", "--partial", "--append"] if limitado else []
        transporte = " ".join(["ssh", "-p", str(PORTA_DO_SSHD)] + self.ssh)
        return ["rsync"] + limite + ["-e", transporte, origem, alvo]

    def limpar_destino(self):
        for item in self.destino.iterdir():
            item.unlink()

    def maior_no_destino(self):
        maior = 0
        for item in self.destino.iterdir():
            try:
                maior = max(maior, item.stat().st_size)
            except FileNotFoundError:
                pass  # o temporário mudou de nome entre listar e ler
        return maior

    def conferir(self, ferramenta):
        chegou = self.destino / self.origem.name
        if subprocess.run(["cmp", "-s", str(self.origem), str(chegou)]).returncode != 0:
            raise Falha(f"integridade: o arquivo do {ferramenta} chegou diferente da origem")

    def enviar(self, ferramenta, limitado):
        """Roda o envio até o emissor sair e devolve os segundos e o que ele imprimiu."""
        inicio = time.perf_counter()
        saida = rodar(self.comando(ferramenta, limitado), env=self.ambiente)
        segundos = time.perf_counter() - inicio
        self.conferir(ferramenta)
        return segundos, saida

    def medir_inteiro(self, ferramenta):
        self.limpar_destino()
        # A escrita pendente do envio anterior não pode entrar neste tempo.
        os.sync()
        return self.enviar(ferramenta, False)[0]

    def medir_corte(self, ferramenta):
        """Mata o emissor em 50% e repete o envio. Devolve os segundos da queda ao fim e o que foi reaproveitado."""
        self.limpar_destino()
        os.sync()
        metade = self.tamanho // 2
        inicio = time.perf_counter()
        # Grupo próprio: o scp e o rsync têm o ssh como filho, e a queda leva os dois.
        emissor = subprocess.Popen(
            self.comando(ferramenta, True),
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            env=self.ambiente,
            start_new_session=True,
        )
        try:
            while self.maior_no_destino() < metade:
                if emissor.poll() is not None:
                    raise Falha(f"o {ferramenta} saiu com {emissor.returncode} antes do corte")
                if time.perf_counter() - inicio > PRAZO:
                    raise Falha(f"o {ferramenta} não chegou a 50% em {PRAZO} s")
                time.sleep(0.01)
            ate_o_corte = time.perf_counter() - inicio
        finally:
            if emissor.poll() is None:
                os.killpg(emissor.pid, signal.SIGKILL)
                emissor.wait()

        if ate_o_corte < 0.9 * metade / LIMITE:
            raise Falha(f"o {ferramenta} ignorou o limite: chegou a 50% em {ate_o_corte:.1f} s")

        # O scp e o rsync deixam no destino um processo que ainda grava. O relógio deles só começa depois que ele para,
        # o que não penaliza nenhum dos dois; o filehaul espera sozinho e conta desde a queda.
        if ferramenta != "filehaul":
            self.esperar_destino_parar()

        segundos, saida = self.enviar(ferramenta, True)

        if ferramenta != "filehaul":
            return segundos, None

        achado = re.search(r"reaproveitados=(\d+)", saida)
        reaproveitados = int(achado.group(1)) if achado else 0
        if reaproveitados < REAPROVEITADO_MINIMO * self.tamanho:
            raise Falha(f"o filehaul não retomou: só {reaproveitados} bytes reaproveitados depois do corte em 50%")

        return segundos, reaproveitados

    def esperar_destino_parar(self):
        def retrato():
            return sorted((item.name, item.stat().st_size) for item in self.destino.iterdir())

        antes = None
        while True:
            try:
                agora = retrato()
            except FileNotFoundError:
                agora = None
            if agora is not None and agora == antes:
                return
            antes = agora
            time.sleep(0.3)


def opcoes_ssh(*opcoes):
    return [parte for opcao in opcoes for parte in ("-o", opcao)]


def rodar(comando, **extras):
    resultado = subprocess.run(comando, capture_output=True, text=True, timeout=PRAZO, **extras)
    if resultado.returncode != 0:
        raise Falha(f"{Path(comando[0]).name} saiu com {resultado.returncode}: {resultado.stderr.strip()}")
    return resultado.stdout


def esperar(pronto, processo, o_que):
    limite = time.monotonic() + 15
    while not pronto():
        if processo.poll() is not None or time.monotonic() > limite:
            raise Falha(f"não subiu {o_que}; a porta está livre?")
        time.sleep(0.05)


def criar_origem(caminho, tamanho):
    with caminho.open("wb") as arquivo:
        falta = tamanho
        while falta > 0:
            parte = min(falta, MIB)
            arquivo.write(os.urandom(parte))
            falta -= parte


def ler_tamanho(texto):
    achado = re.fullmatch(r"(\d+)([KMG]?)", texto.upper())
    if not achado or int(achado[1]) == 0:
        raise argparse.ArgumentTypeError("use um número maior que zero, como 2G ou 512M")
    return int(achado[1]) << {"": 0, "K": 10, "M": 20, "G": 30}[achado[2]]


def ambiente_medido(bancada):
    """Máquina e versões. Nada daqui leva caminho nem nome de usuário."""

    def saida_de(*comando):
        try:
            resultado = subprocess.run(comando, capture_output=True, text=True)
        except FileNotFoundError:
            return ""
        return (resultado.stdout or resultado.stderr).strip()

    commit = saida_de("git", "-C", str(RAIZ), "rev-parse", "--short", "HEAD")
    if saida_de("git", "-C", str(RAIZ), "status", "--porcelain", "--", "src", "Cargo.toml", "Cargo.lock"):
        commit += " com alterações locais"

    if sys.platform == "darwin":
        processador = saida_de("sysctl", "-n", "machdep.cpu.brand_string")
        sistema = f"macOS {platform.mac_ver()[0]}"
    else:
        processador = platform.processor()
        sistema = f"{platform.system()} {platform.release()}"
    memoria = os.sysconf("SC_PAGE_SIZE") * os.sysconf("SC_PHYS_PAGES") / (1 << 30)

    conexao = subprocess.run(
        ["ssh", "-v", "-p", str(PORTA_DO_SSHD)] + bancada.ssh[:-2] + ["127.0.0.1", "true"],
        capture_output=True,
        text=True,
        timeout=PRAZO,
    )
    cifra = re.search(r"client->server cipher: (\S+)", conexao.stderr)

    return {
        "Máquina": f"{processador}, {os.cpu_count()} núcleos, {memoria:.0f} GB, {platform.machine()}",
        "Sistema": sistema,
        "filehaul": f"release, commit {commit}, 4 conexões",
        "ssh, scp e sshd": saida_de("ssh", "-V"),
        "rsync": ", ".join(saida_de("rsync", "--version").splitlines()[:2]),
        "Cifra negociada pelo ssh": cifra[1] if cifra else "não identificada",
    }


def numero(valor, casas=2):
    return f"{valor:.{casas}f}".replace(".", ",")


def tabela(cabecalho, linhas):
    partes = [cabecalho, ["---"] * len(cabecalho)] + linhas
    return "\n".join("| " + " | ".join(linha) + " |" for linha in partes)


def avaliar(inteiros, cortes):
    """Devolve as linhas de veredito e se todas passaram."""
    mediana = {ferramenta: statistics.median(tempos) for ferramenta, tempos in inteiros.items()}
    retomada = {ferramenta: statistics.median(tempos) for ferramenta, tempos in cortes.items()}
    vereditos = []
    passou = True
    for ferramenta, minimo in VEZES.items():
        vezes = mediana[ferramenta] / mediana["filehaul"]
        ok = vezes >= minimo
        passou = passou and ok
        vereditos.append(
            f"Critério 13, {ferramenta}: a vazão do filehaul foi {numero(vezes)} vezes a do {ferramenta} "
            f"(mínimo {numero(minimo, 1)}). {'Atingido' if ok else 'Não atingido'}."
        )

    ok = retomada["filehaul"] < retomada["scp"]
    vereditos.append(
        f"Critério 14: o filehaul concluiu a partir da queda em {numero(retomada['filehaul'])} s, e o scp reenviou o "
        f"arquivo inteiro em {numero(retomada['scp'])} s. {'Atingido' if ok else 'Não atingido'}."
    )
    return vereditos, passou and ok


def relatorio(tamanho, rodadas, ambiente, inteiros, cortes, reaproveitados, vereditos, cargas):
    tamanho_em_mib = tamanho / MIB
    linhas_a = []
    for ferramenta in FERRAMENTAS:
        tempos = inteiros[ferramenta]
        mediana = statistics.median(tempos)
        linhas_a.append([
            ferramenta,
            f"{numero(mediana)} s",
            f"{numero(tamanho_em_mib / mediana, 0)} MiB/s",
            f"{numero(min(tempos))} a {numero(max(tempos))} s",
        ])

    como_retoma = {
        "filehaul": f"reaproveita o parcial (mediana de {numero(statistics.median(reaproveitados) / MIB, 0)} MiB)",
        "scp": "não retoma: reenvia o arquivo inteiro",
        "rsync": "`--partial --append`",
    }
    linhas_b = []
    for ferramenta in FERRAMENTAS:
        tempos = cortes[ferramenta]
        linhas_b.append([
            ferramenta,
            como_retoma[ferramenta],
            f"{numero(statistics.median(tempos))} s",
            f"{numero(min(tempos))} a {numero(max(tempos))} s",
        ])

    maquina = "\n".join(f"- {nome}: {valor}" for nome, valor in ambiente.items())
    return f"""# filehaul: comparação com scp e rsync

Gerado por `python3 bench/comparar.py --tamanho {tamanho_em_mib:.0f}M --rodadas {rodadas}` em \
{datetime.date.today().isoformat()}. Não edite à mão: rode de novo.

## Máquina e versões

{maquina}
- Carga média da máquina (1 min) no começo e no fim: {numero(cargas[0])} e {numero(cargas[1])}

## Método

- Arquivo de {numero(tamanho_em_mib, 0)} MiB de bytes aleatórios, origem e destino no mesmo disco, tudo em `127.0.0.1`.
- O receptor do filehaul escuta em {PORTA_DO_FILEHAUL}. `scp` e `rsync` falam com um `sshd` sem privilégio em \
{PORTA_DO_SSHD}, com chaves temporárias e sem ler a configuração ssh de quem roda.
- O tempo vai do início do comando até o emissor sair. No filehaul isso inclui o `sync_all` do receptor.
- As três ferramentas se alternam dentro de cada rodada, com um `sync` do sistema antes de cada envio, fora do tempo.
- Depois de cada envio o arquivo recebido é comparado com a origem por `cmp`.
- `scp` e `rsync` rodam com as opções padrão, sem compressão. No cenário do corte entram as opções de limite e, no \
`rsync`, as de retomada.

**Sobre o `fsync`:** `scp` e `rsync` não fazem `fsync` por padrão, e o filehaul faz. Quando os dois primeiros saem, o \
arquivo pode estar só na memória do destino; quando o filehaul sai, o destino já pediu a gravação dele. O tempo do filehaul \
paga esse passo, e o dos outros não. No macOS, o `sync_all` do Rust pede também o esvaziamento do cache do disco.

## Arquivo inteiro

Mediana de {rodadas} rodadas, sem limite de velocidade.

{tabela(["Ferramenta", "Tempo", "Vazão", "Menor a maior"], linhas_a)}

## Corte em 50%

Todos limitados a {LIMITE // MIB} MiB/s, cada um pela própria opção. O emissor e o `ssh` dele levam `SIGKILL` quando o \
destino chega à metade, e o mesmo comando é repetido. O tempo vai da queda até o fim. Para `scp` e `rsync`, a espera \
pelo processo antigo parar de gravar no destino ficou fora da conta. O limite de cada programa não é exato: no \
reenvio, o `scp` andou a {numero(tamanho_em_mib / statistics.median(cortes["scp"]), 0)} MiB/s. Mediana de {rodadas} \
rodadas.

{tabela(["Ferramenta", "Depois da queda", "Tempo até concluir", "Menor a maior"], linhas_b)}

## Critérios

{chr(10).join("- " + veredito for veredito in vereditos)}

## O que esta medição não cobre

- Rede de verdade. Loopback não tem latência, perda nem banda limitada: mede processador, disco e o custo de cada \
protocolo. Numa rede mais lenta que isso, a diferença no arquivo inteiro tende a sumir.
- Duas máquinas, Linux, disco lento e arquivo maior que a memória. A origem é lida do cache.
- Queda de rede ou do destino: aqui só o emissor morre, e o sistema fecha a conexão na hora.
- Outras opções. Outra cifra no `ssh` (como AES-GCM), várias cópias em paralelo ou o rsync 3 podem dar outros números.
- Máquina ociosa. Ela era dividida com outros trabalhos, e a carga acima mostra quanto; a faixa entre a menor e a \
maior rodada dá a ideia do ruído.
"""


def medir(tamanho, rodadas, saida):
    if not BINARIO.is_file():
        raise Falha("falta o binário: rode cargo build --release --locked")

    cargas = [os.getloadavg()[0]]
    inteiros = {ferramenta: [] for ferramenta in FERRAMENTAS}
    cortes = {ferramenta: [] for ferramenta in FERRAMENTAS}
    reaproveitados = []
    with Bancada(tamanho) as bancada:
        ambiente = ambiente_medido(bancada)
        for rodada in range(rodadas):
            for ferramenta in FERRAMENTAS:
                segundos = bancada.medir_inteiro(ferramenta)
                inteiros[ferramenta].append(segundos)
                print(f"inteiro {rodada + 1}/{rodadas} {ferramenta}: {segundos:.2f} s", flush=True)
        for rodada in range(rodadas):
            for ferramenta in FERRAMENTAS:
                segundos, reaproveitado = bancada.medir_corte(ferramenta)
                cortes[ferramenta].append(segundos)
                if reaproveitado is not None:
                    reaproveitados.append(reaproveitado)
                print(f"corte {rodada + 1}/{rodadas} {ferramenta}: {segundos:.2f} s", flush=True)
    cargas.append(os.getloadavg()[0])

    vereditos, passou = avaliar(inteiros, cortes)
    saida.write_text(
        relatorio(tamanho, rodadas, ambiente, inteiros, cortes, reaproveitados, vereditos, cargas), encoding="utf-8"
    )
    print("\n".join(vereditos))
    return passou


def main():
    argumentos = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    argumentos.add_argument("--tamanho", type=ler_tamanho, default="2G", help="tamanho do arquivo (padrão 2G)")
    argumentos.add_argument("--rodadas", type=int, default=5, help="rodadas por ferramenta (padrão 5)")
    argumentos.add_argument(
        "--saida", type=Path, default=RAIZ / "docs" / "comparacao.md", help="onde escrever o relatório"
    )
    opcoes = argumentos.parse_args()
    if opcoes.rodadas < 1:
        argumentos.error("--rodadas precisa ser pelo menos 1")

    # SIGTERM também passa pela limpeza da bancada.
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(143))
    try:
        passou = medir(opcoes.tamanho, opcoes.rodadas, opcoes.saida)
    except (Falha, subprocess.TimeoutExpired) as falha:
        print(f"erro: {falha}", file=sys.stderr)
        return 1
    return 0 if passou else 1


if __name__ == "__main__":
    sys.exit(main())
