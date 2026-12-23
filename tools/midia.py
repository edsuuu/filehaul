#!/usr/bin/env python3
"""Grava uma sessão real do zarpa e gera a mídia do site. Só biblioteca padrão; pede Chrome e ffmpeg.

    cargo build --release --locked
    python3 tools/midia.py

Sobe um receptor em 127.0.0.1:4219 numa pasta temporária, envia 1 GiB a 50 MiB/s por um pty, aperta Ctrl-C na
metade, repete o comando e confere a raiz. Grava site/midia/demo.cast (asciinema v2), desenha as telas num Chrome sem
janela (uma execução só), monta demo.mp4 e os PNG, e escreve a mesma sessão em texto dentro de site/index.html.

Fora do vídeo, grava dois prints: a recusa de um nome hostil e as tabelas do relatório que o QA deixou em
docs/evidencias/qa/comparacao.md (QA_SAIDA=docs/evidencias/qa sh qa/validar.sh).
"""
import base64
import fcntl
import html
import json
import os
import pty
import re
import select
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import time
from pathlib import Path

PROJETO = Path(__file__).resolve().parent.parent
MIDIA = PROJETO / "site" / "midia"
COMPARACAO = PROJETO / "docs" / "evidencias" / "qa" / "comparacao.md"
INDICE = PROJETO / "site" / "index.html"
ZARPA = PROJETO / "target" / "release" / "zarpa"
CHROME = "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"
PORTA = 4219
TAMANHO = 1 << 30
COLUNAS, LINHAS = 100, 30
BANDEIRAS = {
    "P": "a embarcação vai partir: enviando",
    "X": "suspendam a manobra: interrompido",
    "K": "quero falar com você: retomando",
    "Q": "embarcação sã: conferido",
}


class Gravacao:
    """Eventos do .cast: [segundos, "o", texto] é saída no terminal e [segundos, "m", letra] troca a bandeira."""

    def __init__(self):
        self.inicio = time.monotonic()
        self.eventos = []

    def marcar(self, tipo, dados):
        self.eventos.append([round(time.monotonic() - self.inicio, 3), tipo, dados])

    def digitar(self, comando):
        self.marcar("o", "$ ")
        time.sleep(0.4)
        for letra in comando:
            self.marcar("o", letra)
            time.sleep(0.02)
        time.sleep(0.3)
        self.marcar("o", "\r\n")

    def rodar(self, argumentos, pasta, ambiente, entrada=None, cortar_em=None, programa=str(ZARPA), recusa=False):
        """Roda num pty. Com `cortar_em`, aperta Ctrl-C quando o andamento chega a essa porcentagem. Com `recusa`,
        o comando tem de falhar."""
        pid, terminal = pty.fork()
        if pid == 0:
            os.chdir(pasta)
            if entrada:
                os.dup2(os.open(entrada, os.O_RDONLY), 0)
            os.execve(programa, [os.path.basename(programa), *argumentos], ambiente)
        cortou = False
        while True:
            if not select.select([terminal], [], [], 30)[0]:
                os.kill(pid, signal.SIGKILL)
                raise RuntimeError("o zarpa ficou 30 s sem escrever nada")
            try:
                dados = os.read(terminal, 4096)
            except OSError:
                break
            if not dados:
                break
            texto = dados.decode("utf-8", "replace")
            self.marcar("o", texto)
            porcento = re.findall(r"(\d+)%", texto)
            if cortar_em and not cortou and porcento and int(porcento[-1]) >= cortar_em:
                os.write(terminal, b"\x03")
                cortou = True
        os.close(terminal)
        codigo = os.waitpid(pid, 0)[1]
        if bool(cortar_em) != cortou or (codigo != 0) != (cortou or recusa):
            raise RuntimeError(f"zarpa {argumentos[0]} terminou fora do esperado: estado {codigo}")


def gravar(temporaria):
    """A sessão inteira. Os comandos usam caminhos relativos para nada da máquina aparecer na gravação."""
    with socket.socket() as sonda:
        sonda.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        sonda.bind(("127.0.0.1", PORTA))
    (temporaria / "recebidos").mkdir()
    with open(temporaria / "video.mkv", "wb") as arquivo:
        for _ in range(TAMANHO >> 20):
            arquivo.write(os.urandom(1 << 20))
    ambiente = {"PATH": "/usr/bin:/bin", "ZARPA_HOME": str(temporaria / "identidade")}
    receptor = subprocess.Popen(
        [str(ZARPA), "receber", "recebidos", "--escutar", f"127.0.0.1:{PORTA}"],
        cwd=temporaria, env=ambiente, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True,
    )
    try:
        bilhete = receptor.stdout.readline()
        if not bilhete.startswith("zarpa1://"):
            raise RuntimeError("o receptor não mostrou o bilhete")
        (temporaria / "bilhete.txt").write_text(bilhete)
        os.sync()
        sessao = Gravacao()
        envio = ["enviar", "-", "video.mkv", "--limite", "50M"]
        comando = "zarpa enviar - video.mkv --limite 50M < bilhete.txt"
        sessao.marcar("m", "P")
        sessao.digitar(comando)
        sessao.rodar(envio, temporaria, ambiente, entrada="bilhete.txt", cortar_em=50)
        sessao.marcar("m", "X")
        sessao.marcar("o", "\r\n")
        time.sleep(2)
        sessao.marcar("m", "K")
        sessao.digitar(comando)
        sessao.rodar(envio, temporaria, ambiente, entrada="bilhete.txt")
        sessao.marcar("m", "Q")
        time.sleep(1.5)
        sessao.digitar("zarpa raiz recebidos/video.mkv")
        sessao.rodar(["raiz", "recebidos/video.mkv"], temporaria, ambiente)
        time.sleep(3)
        sessao.marcar("o", "$ ")

        recusa = Gravacao()
        recusa.marcar("m", "X")
        recusa.digitar("zarpa enviar - video.mkv --nome ../.zshrc < bilhete.txt")
        recusa.rodar(envio[:3] + ["--nome", "../.zshrc"], temporaria, ambiente, entrada="bilhete.txt", recusa=True)
        recusa.digitar("ls -A recebidos")
        recusa.rodar(["-A", "recebidos"], temporaria, ambiente, programa="/bin/ls")

        relatorio = str(COMPARACAO.relative_to(PROJETO))
        comparacao = Gravacao()
        comparacao.marcar("m", "Q")
        padrao = "^([|]|## (Arquivo|Corte)|- Crit)"
        comparacao.digitar(f"grep -E '{padrao}' {relatorio}")
        comparacao.rodar(["-E", padrao, relatorio], PROJETO, ambiente, programa="/usr/bin/grep")
        return sessao.eventos, {
            "recusa.png": ("suspendam a manobra: nome recusado", recusa.eventos),
            "comparacao.png": ("embarcação sã: comparação medida", comparacao.eventos),
        }
    finally:
        receptor.kill()
        receptor.wait()


class Tela:
    """O bastante de um terminal para a saída do zarpa, que só usa \\r e \\n, sem sequência ESC."""

    def __init__(self):
        # Cada linha guarda o texto e os estados por que passou antes dele: [(segundos, texto)].
        self.linhas = [{"texto": "", "antes": [], "bandeira": "P"}]
        self.coluna = 0
        self.bandeira = "P"

    def escrever(self, segundos, texto):
        for parte in re.split(r"([\r\n])", texto):
            linha = self.linhas[-1]
            if parte == "\r":
                self.coluna = 0
                if "%" in linha["texto"]:
                    linha["antes"].append((segundos, linha["texto"].rstrip()))
            elif parte == "\n":
                self.linhas.append({"texto": "", "antes": [], "bandeira": self.bandeira})
                self.coluna = 0
            elif parte:
                if not linha["texto"]:
                    linha["bandeira"] = self.bandeira
                atual = linha["texto"]
                linha["texto"] = atual[: self.coluna] + parte + atual[self.coluna + len(parte):]
                self.coluna += len(parte)

    def texto(self):
        return "\n".join(linha["texto"].rstrip() for linha in self.linhas[-LINHAS:])


def quadros(eventos, intervalo=0.2):
    """[(segundos, bandeira, texto)] das telas distintas, no máximo uma por intervalo."""
    tela, saida = Tela(), []
    for posicao, (segundos, tipo, dados) in enumerate(eventos):
        if tipo == "m":
            tela.bandeira = dados
        else:
            tela.escrever(segundos, dados)
        proximo = eventos[posicao + 1][0] if posicao + 1 < len(eventos) else None
        if proximo is not None and int(proximo / intervalo) == int(segundos / intervalo):
            continue
        if not saida or saida[-1][1:] != (tela.bandeira, tela.texto()):
            saida.append((segundos, tela.bandeira, tela.texto()))
    return saida


def em_html(eventos):
    """A sessão em texto real para a página. As linhas de andamento levam os estados gravados, para repetir."""
    tela = Tela()
    for segundos, tipo, dados in eventos:
        if tipo == "m":
            tela.bandeira = dados
        else:
            tela.escrever(segundos, dados)
    linhas = []
    for linha in tela.linhas:
        texto = linha["texto"].rstrip()
        if not texto:
            continue
        atributos = f' data-bandeira="{linha["bandeira"]}"'
        if linha["antes"]:
            base = linha["antes"][0][0]
            estados = [[round(s - base, 2), t] for s, t in linha["antes"] if t]
            atributos += f' data-quadros="{html.escape(json.dumps(estados, ensure_ascii=False))}"'
        linhas.append(f"<span{atributos}>{html.escape(texto)}</span>")
    return "\n".join(linhas)


def escrever_no_indice(eventos):
    pagina = INDICE.read_text(encoding="utf-8")
    nova, trocas = re.subn(
        r"(<!-- sessao:inicio -->).*?(<!-- sessao:fim -->)",
        lambda m: m.group(1) + em_html(eventos) + m.group(2),
        pagina,
        flags=re.S,
    )
    if trocas != 1:
        raise RuntimeError("site/index.html precisa de um par <!-- sessao:inicio --> e <!-- sessao:fim -->")
    INDICE.write_text(nova, encoding="utf-8")


class Chrome:
    """Chrome sem janela falando o protocolo de depuração pelos descritores 3 e 4, sem porta de rede."""

    def __init__(self, perfil):
        le_chrome, escreve = os.pipe()
        le, escreve_chrome = os.pipe()
        alto_le = fcntl.fcntl(le_chrome, fcntl.F_DUPFD, 10)
        alto_escreve = fcntl.fcntl(escreve_chrome, fcntl.F_DUPFD, 10)

        def ligar():
            os.dup2(alto_le, 3)
            os.dup2(alto_escreve, 4)

        self.processo = subprocess.Popen(
            [CHROME, "--headless=new", "--remote-debugging-pipe", f"--user-data-dir={perfil}",
             "--no-first-run", "--no-default-browser-check", "--hide-scrollbars", "--allow-file-access-from-files"],
            preexec_fn=ligar, close_fds=False, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
        )
        for descritor in (le_chrome, escreve_chrome, alto_le, alto_escreve):
            os.close(descritor)
        self.le, self.escreve = le, escreve
        self.resto, self.numero, self.sessao, self.eventos = b"", 0, None, []
        alvo = self.pedir("Target.createTarget", url="about:blank")["targetId"]
        self.sessao = self.pedir("Target.attachToTarget", targetId=alvo, flatten=True)["sessionId"]
        self.pedir("Page.enable")
        self.pedir("Runtime.enable")

    def receber(self):
        while b"\0" not in self.resto:
            if not select.select([self.le], [], [], 60)[0]:
                raise RuntimeError("o Chrome parou de responder")
            dados = os.read(self.le, 1 << 20)
            if not dados:
                raise RuntimeError("o Chrome fechou o canal")
            self.resto += dados
        mensagem, self.resto = self.resto.split(b"\0", 1)
        return json.loads(mensagem)

    def pedir(self, metodo, **parametros):
        self.numero += 1
        pedido = {"id": self.numero, "method": metodo, "params": parametros}
        if self.sessao:
            pedido["sessionId"] = self.sessao
        dados = json.dumps(pedido).encode() + b"\0"
        while dados:
            dados = dados[os.write(self.escreve, dados):]
        while True:
            resposta = self.receber()
            if resposta.get("id") != self.numero:
                self.eventos.append(resposta)
                continue
            if "error" in resposta:
                raise RuntimeError(f"{metodo}: {resposta['error']['message']}")
            return resposta["result"]

    def avaliar(self, expressao):
        resposta = self.pedir("Runtime.evaluate", expression=expressao, awaitPromise=True, returnByValue=True)
        if "exceptionDetails" in resposta:
            raise RuntimeError(resposta["exceptionDetails"]["exception"]["description"])
        return resposta["result"].get("value")

    def abrir(self, url, largura, altura, escala=1):
        self.pedir("Emulation.setDeviceMetricsOverride", width=largura, height=altura, deviceScaleFactor=escala,
                   mobile=largura < 768)
        self.eventos = []
        self.pedir("Page.navigate", url=url)
        while not any(e.get("method") == "Page.loadEventFired" for e in self.eventos):
            self.eventos.append(self.receber())

    def foto(self, destino, **parametros):
        """Com `clip={x, y, width, height, scale}`, fotografa só o recorte."""
        dados = self.pedir("Page.captureScreenshot", format="png", **parametros)["data"]
        Path(destino).write_bytes(base64.b64decode(dados))

    def fechar(self):
        try:
            self.sessao = None
            self.pedir("Browser.close")
            self.processo.wait(10)
        except (OSError, RuntimeError, subprocess.TimeoutExpired):
            self.processo.kill()
            self.processo.wait()
        os.close(self.le)
        os.close(self.escreve)


QUADRO = """<!doctype html><meta charset="utf-8"><style>
@font-face { font-family: Titulo; src: url("FONTE") format("woff2"); }
body { margin: 0; width: 1280px; height: 720px; overflow: hidden; background: #061224; color: #e6ecf5; }
header { display: flex; align-items: center; gap: 18px; padding: 24px 40px; background: #0b1f3a;
         border-bottom: 6px solid #ffcc00; font: 800 44px/1 Titulo, sans-serif; text-transform: uppercase; }
header span { margin-left: auto; font: 20px ui-monospace, Menlo, monospace; }
svg { width: 66px; height: 50px; outline: 2px solid #f5f7fa; }
pre { margin: 0; padding: 36px 40px; font: 19px/1.7 ui-monospace, Menlo, monospace; white-space: pre-wrap;
      overflow-wrap: anywhere; }
</style><header>zarpa <span id="legenda"></span><svg id="bandeira" viewBox="0 0 60 48"></svg></header><pre></pre>
<script>
const desenhos = {
  P: '<path fill="#2456a6" d="M0 0h60v48H0z"/><path fill="#f5f7fa" d="M20 16h20v16H20z"/>',
  X: '<path fill="#f5f7fa" d="M0 0h60v48H0z"/><path fill="#2456a6" d="M24 0h12v48H24zM0 18h60v12H0z"/>',
  K: '<path fill="#ffcc00" d="M0 0h30v48H0z"/><path fill="#2456a6" d="M30 0h30v48H30z"/>',
  Q: '<path fill="#ffcc00" d="M0 0h60v48H0z"/>'
};
function mostrar(letra, nome, texto) {
  document.querySelector('pre').textContent = texto;
  document.querySelector('#legenda').textContent = letra + ': ' + nome;
  document.querySelector('#bandeira').innerHTML = desenhos[letra];
}
</script>
"""


def recortar(chrome, destino):
    """Foto até o fim do texto, mesmo que ele passe da altura do quadro."""
    fim = chrome.avaliar("Math.ceil(document.querySelector('pre').getBoundingClientRect().bottom)")
    recorte = {"x": 0, "y": 0, "width": 1280, "height": fim, "scale": 1}
    chrome.foto(destino, clip=recorte, captureBeyondViewport=True)


def desenhar(eventos, avulsas, temporaria):
    """Os PNG do site e o vídeo, com uma execução do Chrome."""
    telas = quadros(eventos)
    modelo = temporaria / "quadro.html"
    modelo.write_text(QUADRO.replace("FONTE", (PROJETO / "site/fontes/big-shoulders-display-800.woff2").as_uri()),
                      encoding="utf-8")
    interrompido = next(i for i, (_, bandeira, _) in enumerate(telas) if bandeira == "X")
    def meio(letra):
        andando = [i for i, (_, bandeira, texto) in enumerate(telas) if bandeira == letra and "%" in texto]
        return andando[len(andando) // 2]

    pranchas = {meio("P"): "envio.png", interrompido: "queda.png", meio("K"): "retomada.png",
                len(telas) - 1: "conferido.png"}
    lista = []
    chrome = Chrome(temporaria / "chrome")
    try:
        chrome.abrir(modelo.as_uri(), 1280, 720)
        chrome.avaliar("document.fonts.ready.then(() => true)")
        for posicao, (segundos, bandeira, texto) in enumerate(telas):
            chrome.avaliar(f"mostrar({json.dumps(bandeira)}, {json.dumps(BANDEIRAS[bandeira])}, {json.dumps(texto)})")
            quadro = temporaria / f"q{posicao:04}.png"
            chrome.foto(quadro)
            if pranchas.get(posicao) == "conferido.png":
                # Capa do vídeo: mesma proporção dele.
                shutil.copyfile(quadro, MIDIA / "conferido.png")
            elif posicao in pranchas:
                # Print da página: sem o fundo vazio abaixo do texto, para continuar legível reduzido.
                recortar(chrome, MIDIA / pranchas[posicao])
            proximo = telas[posicao + 1][0] if posicao + 1 < len(telas) else segundos + 3
            lista.append(f"file '{quadro.name}'\nduration {max(proximo - segundos, 0.04):.3f}\n")
        for nome, (legenda, gravados) in avulsas.items():
            _, bandeira, texto = quadros(gravados)[-1]
            chrome.avaliar(f"mostrar({json.dumps(bandeira)}, {json.dumps(legenda)}, {json.dumps(texto.rstrip())})")
            recortar(chrome, MIDIA / nome)
    finally:
        chrome.fechar()
    # O concat do ffmpeg ignora a duração do último item se ele não for repetido.
    lista.append(f"file 'q{len(telas) - 1:04}.png'\n")
    (temporaria / "lista.txt").write_text("".join(lista))
    subprocess.run(
        ["ffmpeg", "-v", "error", "-y", "-f", "concat", "-i", str(temporaria / "lista.txt"), "-vf",
         "fps=15,format=yuv420p", "-c:v", "libx264", "-crf", "24", "-movflags", "+faststart", str(MIDIA / "demo.mp4")],
        check=True,
    )


def conferir_tela():
    tela = Tela()
    tela.escrever(0, "$ a\r\n 10%\r 99%\r    \rfim\r\n")
    assert tela.texto() == "$ a\nfim\n", repr(tela.texto())
    assert [texto for _, texto in tela.linhas[1]["antes"]] == [" 10%", " 99%"]
    assert quadros([[0, "m", "P"], [1, "o", "x"], [1.01, "o", "y"]]) == [(0, "P", ""), (1.01, "P", "xy")]


def main():
    conferir_tela()
    if sys.argv[1:] == ["--conferir"]:
        return
    if not ZARPA.is_file():
        sys.exit("falta o binário: rode cargo build --release --locked")
    if not COMPARACAO.is_file():
        sys.exit("falta o relatório do QA: rode QA_SAIDA=docs/evidencias/qa sh qa/validar.sh")
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(1))
    MIDIA.mkdir(parents=True, exist_ok=True)
    temporaria = Path(tempfile.mkdtemp(prefix="zarpa-", dir="/private/tmp"))
    try:
        eventos, avulsas = gravar(temporaria)
        cabecalho = {"version": 2, "width": COLUNAS, "height": LINHAS}
        linhas = [cabecalho] + eventos
        (MIDIA / "demo.cast").write_text(
            "".join(json.dumps(linha, ensure_ascii=False) + "\n" for linha in linhas), encoding="utf-8"
        )
        desenhar(eventos, avulsas, temporaria)
        escrever_no_indice(eventos)
    finally:
        shutil.rmtree(temporaria, ignore_errors=True)
    print(f"mídia em {MIDIA.relative_to(PROJETO)}; sessão escrita em {INDICE.relative_to(PROJETO)}")


if __name__ == "__main__":
    main()
