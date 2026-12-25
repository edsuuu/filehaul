#!/usr/bin/env python3
"""Grava uma sessão real do filehaul e gera a mídia do site. Só biblioteca padrão; pede Chrome e ffmpeg.

    cargo build --release --locked
    python3 tools/midia.py

Sobe um receptor em 127.0.0.1:4569 numa pasta temporária, envia 1 GiB a 50 MiB/s por um pty, aperta Ctrl-C na
metade, repete o comando e confere a raiz. Grava site/media/demo.cast (asciinema v2), desenha as telas num Chrome sem
janela (uma execução só), monta demo.mp4 e os PNG, e escreve a mesma sessão em texto dentro de site/index.html.
Com --indice, só reescreve a página a partir do demo.cast que já existe.

A guia de remessa da página (ponto da queda, peso de cada viagem, saída do canhoto e lacre) sai da mesma sessão. Fora do vídeo, grava o print da
recusa de um nome hostil.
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
MIDIA = PROJETO / "site" / "media"
INDICE = PROJETO / "site" / "index.html"
FILEHAUL = PROJETO / "target" / "release" / "filehaul"
CHROME = "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"
PORTA = 4569
TAMANHO = 1 << 30
VOLUME = 4 << 20
COLUNAS, LINHAS = 100, 30
# Estado da gravação e o nome dele na página.
ESTADOS = {"enviando": "sending", "interrompido": "interrupted", "retomando": "resumed", "conferido": "verified"}


class Gravacao:
    """Eventos do .cast: [segundos, "o", texto] é saída no terminal e [segundos, "m", estado] troca o carimbo."""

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

    def rodar(self, argumentos, pasta, ambiente, entrada=None, cortar_em=None, programa=str(FILEHAUL), recusa=False):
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
                raise RuntimeError("o filehaul ficou 30 s sem escrever nada")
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
            raise RuntimeError(f"filehaul {argumentos[0]} terminou fora do esperado: estado {codigo}")


def gravar(temporaria):
    """A sessão inteira. Os comandos usam caminhos relativos para nada da máquina aparecer na gravação."""
    with socket.socket() as sonda:
        sonda.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        sonda.bind(("127.0.0.1", PORTA))
    (temporaria / "recebidos").mkdir()
    with open(temporaria / "video.mkv", "wb") as arquivo:
        for _ in range(TAMANHO >> 20):
            arquivo.write(os.urandom(1 << 20))
    ambiente = {"PATH": "/usr/bin:/bin", "FILEHAUL_HOME": str(temporaria / "identidade")}
    receptor = subprocess.Popen(
        [str(FILEHAUL), "receber", "recebidos", "--escutar", f"127.0.0.1:{PORTA}"],
        cwd=temporaria, env=ambiente, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True,
    )
    try:
        bilhete = receptor.stdout.readline()
        if not bilhete.startswith("filehaul1://"):
            raise RuntimeError("o receptor não mostrou o bilhete")
        (temporaria / "bilhete.txt").write_text(bilhete)
        os.sync()
        sessao = Gravacao()
        envio = ["enviar", "-", "video.mkv", "--limite", "50M"]
        comando = "filehaul enviar - video.mkv --limite 50M < bilhete.txt"
        sessao.marcar("m", "enviando")
        sessao.digitar(comando)
        sessao.rodar(envio, temporaria, ambiente, entrada="bilhete.txt", cortar_em=50)
        sessao.marcar("m", "interrompido")
        sessao.marcar("o", "\r\n")
        time.sleep(2)
        sessao.marcar("m", "retomando")
        sessao.digitar(comando)
        sessao.rodar(envio, temporaria, ambiente, entrada="bilhete.txt")
        sessao.marcar("m", "conferido")
        time.sleep(1.5)
        sessao.digitar("filehaul raiz recebidos/video.mkv")
        sessao.rodar(["raiz", "recebidos/video.mkv"], temporaria, ambiente)
        time.sleep(3)
        sessao.marcar("o", "$ ")

        recusa = Gravacao()
        recusa.marcar("m", "recusado")
        recusa.digitar("filehaul enviar - video.mkv --nome ../.zshrc < bilhete.txt")
        recusa.rodar(envio[:3] + ["--nome", "../.zshrc"], temporaria, ambiente, entrada="bilhete.txt", recusa=True)
        recusa.digitar("ls -A recebidos")
        recusa.rodar(["-A", "recebidos"], temporaria, ambiente, programa="/bin/ls")
        return sessao.eventos, recusa.eventos
    finally:
        receptor.kill()
        receptor.wait()


class Tela:
    """O bastante de um terminal para a saída do filehaul, que só usa \\r e \\n, sem sequência ESC."""

    def __init__(self):
        # Cada linha guarda o texto e os estados por que passou antes dele: [(segundos, texto)].
        self.linhas = [{"texto": "", "antes": [], "estado": "enviando"}]
        self.coluna = 0
        self.estado = "enviando"

    def escrever(self, segundos, texto):
        for parte in re.split(r"([\r\n])", texto):
            linha = self.linhas[-1]
            if parte == "\r":
                self.coluna = 0
                if "%" in linha["texto"]:
                    linha["antes"].append((segundos, linha["texto"].rstrip()))
            elif parte == "\n":
                self.linhas.append({"texto": "", "antes": [], "estado": self.estado})
                self.coluna = 0
            elif parte:
                if not linha["texto"]:
                    linha["estado"] = self.estado
                atual = linha["texto"]
                linha["texto"] = atual[: self.coluna] + parte + atual[self.coluna + len(parte):]
                self.coluna += len(parte)

    def texto(self):
        return "\n".join(linha["texto"].rstrip() for linha in self.linhas[-LINHAS:])


def quadros(eventos, intervalo=0.2):
    """[(segundos, estado, texto)] das telas distintas, no máximo uma por intervalo."""
    tela, saida = Tela(), []
    for posicao, (segundos, tipo, dados) in enumerate(eventos):
        if tipo == "m":
            tela.estado = dados
        else:
            tela.escrever(segundos, dados)
        proximo = eventos[posicao + 1][0] if posicao + 1 < len(eventos) else None
        if proximo is not None and int(proximo / intervalo) == int(segundos / intervalo):
            continue
        if not saida or saida[-1][1:] != (tela.estado, tela.texto()):
            saida.append((segundos, tela.estado, tela.texto()))
    return saida


def em_html(eventos):
    """A sessão em texto real para a página. As linhas de andamento levam os estados gravados, para repetir."""
    tela = Tela()
    for segundos, tipo, dados in eventos:
        if tipo == "m":
            tela.estado = dados
        else:
            tela.escrever(segundos, dados)
    linhas = []
    for linha in tela.linhas:
        texto = linha["texto"].rstrip()
        if not texto:
            continue
        atributos = f' data-state="{ESTADOS[linha["estado"]]}"'
        if linha["antes"]:
            base = linha["antes"][0][0]
            estados = [[round(s - base, 2), t] for s, t in linha["antes"] if t]
            atributos += f' data-frames="{html.escape(json.dumps(estados, ensure_ascii=False))}"'
        linhas.append(f"<span{atributos}>{html.escape(texto)}</span>")
    return "\n".join(linhas)


def codigo_de_barras(raiz):
    """Cada dígito da raiz vira uma barra e um espaço: os dois bits altos dão a largura de um, os baixos a do outro."""
    x, barras = 0, []
    for digito in raiz:
        numero = int(digito, 16)
        largura, espaco = (numero >> 2) + 1, (numero & 3) + 1
        barras.append(f"M{x} 0h{largura}v40h-{largura}z")
        x += largura + espaco
    return (f'<svg viewBox="0 0 {x - espaco} 40" preserveAspectRatio="none" aria-hidden="true">'
            f'<path d="{"".join(barras)}"/></svg>')


def escrever_no_indice(eventos):
    sessao = em_html(eventos)
    resumo = re.search(r"concluido .*?bytes=(\d+) enviados=(\d+) reaproveitados=(\d+) .*?raiz=([0-9a-f]{64})", sessao)
    if not resumo or int(resumo[1]) != TAMANHO:
        raise RuntimeError("a sessão não tem a linha concluido do arquivo inteiro")
    enviados, reaproveitados, raiz = int(resumo[2]), int(resumo[3]), resumo[4]
    partes = {
        "session": sessao,
        "weight1": str(reaproveitados >> 20),
        "weight2": str(enviados >> 20),
        "output": resumo[0].split(" raiz=")[0],
        "seal": f'<h2 class="field-name">Lacre: a raiz do arquivo</h2>{codigo_de_barras(raiz)}<code>{raiz}</code>',
    }
    pagina = INDICE.read_text(encoding="utf-8")
    trocas_esperadas = [(rf"(<!-- {nome}:start -->).*?(<!-- {nome}:end -->)", conteudo) for nome, conteudo in partes.items()]
    trocas_esperadas.append((r"(--cut: )[\d.]+()", f"{reaproveitados / TAMANHO:.4f}"))
    for padrao, conteudo in trocas_esperadas:
        pagina, trocas = re.subn(padrao, lambda m: m[1] + conteudo + m[2], pagina, flags=re.S)
        if trocas != 1:
            raise RuntimeError(f"site/index.html precisa ter {padrao} uma vez")
    INDICE.write_text(pagina, encoding="utf-8")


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


QUADRO = """<!doctype html><meta charset="utf-8"><meta name="viewport" content="width=device-width"><style>
@font-face { font-family: Titulo; src: url("FONTE") format("woff2"); }
* { box-sizing: border-box; }
body { margin: 0; background: #061224; color: #e6ecf5; display: flex; flex-direction: column; }
body.video { height: 100vh; }
header { display: flex; align-items: center; gap: 16px; padding: 20px 40px; background: #ffcc00; color: #0b1f3a;
         font: 800 46px/1 Titulo, sans-serif; }
header svg { width: 46px; height: 46px; }
#carimbo { margin-left: auto; padding: 9px 14px 6px; border: 3px solid #0b1f3a; font-size: 30px;
           text-transform: uppercase; transform: rotate(-3deg); }
#carimbo.conferido { background: #0b1f3a; color: #f5f7fa; }
pre { margin: 0; padding: 32px 40px; font: 19px/1.7 ui-monospace, Menlo, monospace; white-space: pre-wrap;
      overflow-wrap: anywhere; }
#volumes { display: grid; grid-template-columns: repeat(64, 1fr); gap: 4px; margin: auto 40px 36px; }
#volumes[hidden] { display: none; }
#volumes i { height: 24px; border: 1px solid #9db0cb; }
#volumes i.antes { background: #ffcc00; border-color: #ffcc00; }
#volumes i.depois { background: #f5f7fa; border-color: #f5f7fa; }
@media (max-width: 800px) {
  header { padding: 14px 24px; font-size: 36px; }
  header svg { width: 36px; height: 36px; }
  #carimbo { font-size: 24px; }
  pre { padding: 20px 24px; font-size: 14px; }
  #volumes { margin: 0 24px 24px; gap: 3px; }
  #volumes i { height: 14px; }
}
</style><header><svg viewBox="0 0 32 32"><path fill="#0b1f3a" d="M0 0h32v32H0z"/><path fill="#ffcc00"
d="M4 4h5v20H4zM11 4h3v20h-3z"/><path fill="#f5f7fa" d="M18 8h3v20h-3zM23 8h5v20h-5z"/></svg>filehaul
<span id="carimbo"></span></header><pre></pre><div id="volumes"></div>
<script>
const volumes = document.querySelector('#volumes');
volumes.innerHTML = '<i></i>'.repeat(TOTAL);
function mostrar(estado, texto) {
  document.querySelector('pre').textContent = texto;
  document.querySelector('#carimbo').textContent = estado;
  document.querySelector('#carimbo').className = estado;
  volumes.hidden = estado === 'recusado';
  // Sem o bloco que o andamento mostra, a segunda viagem ainda não começou ou já terminou.
  const andamento = [...texto.matchAll(/([\\d.]+) MiB de/g)].map((achado) => Math.round(achado[1] / 4));
  const corte = andamento[0] || 0;
  const cheios = texto.includes('concluido') ? TOTAL : Math.max(corte, andamento[1] || 0);
  [...volumes.children].forEach((volume, i) => {
    volume.className = i < corte ? 'antes' : i < cheios ? 'depois' : '';
  });
}
</script>
"""


def desenhar(eventos, recusa, temporaria):
    """Os PNG do site e o vídeo, com uma execução do Chrome."""
    telas = quadros(eventos)
    modelo = temporaria / "quadro.html"
    fonte = (PROJETO / "site/fonts/big-shoulders-display-800.woff2").as_uri()
    modelo.write_text(QUADRO.replace("FONTE", fonte).replace("TOTAL", str(TAMANHO // VOLUME)), encoding="utf-8")
    interrompido = next(tela for tela in telas if tela[1] == "interrompido")
    retomando = [tela for tela in telas if tela[1] == "retomando" and tela[2].count("%") == 2]
    prints = {"queda.png": interrompido, "retomada.png": retomando[len(retomando) // 2],
              "recusa.png": quadros(recusa)[-1]}
    lista = []
    chrome = Chrome(temporaria / "chrome")

    def mostrar(estado, texto):
        chrome.avaliar(f"mostrar({json.dumps(estado)}, {json.dumps(texto)})")

    try:
        chrome.abrir(modelo.as_uri(), 1280, 720)
        chrome.avaliar("document.body.className = 'video'; document.fonts.ready.then(() => true)")
        for posicao, (segundos, estado, texto) in enumerate(telas):
            mostrar(estado, texto)
            quadro = temporaria / f"q{posicao:04}.png"
            chrome.foto(quadro)
            proximo = telas[posicao + 1][0] if posicao + 1 < len(telas) else segundos + 3
            lista.append(f"file '{quadro.name}'\nduration {max(proximo - segundos, 0.04):.3f}\n")
        # Capa do vídeo: o último quadro.
        shutil.copyfile(quadro, MIDIA / "conferido.png")

        # Os prints têm a largura em que a página os mostra, para o texto continuar legível.
        chrome.abrir(modelo.as_uri(), 768, 400, escala=2)
        chrome.avaliar("document.fonts.ready.then(() => true)")
        for nome, (_, estado, texto) in prints.items():
            mostrar(estado, texto.rstrip())
            altura = chrome.avaliar("Math.ceil(document.body.getBoundingClientRect().height)")
            recorte = {"x": 0, "y": 0, "width": 768, "height": altura, "scale": 1}
            chrome.foto(MIDIA / nome, clip=recorte, captureBeyondViewport=True)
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
    assert quadros([[0, "m", "a"], [1, "o", "x"], [1.01, "o", "y"]]) == [(0, "a", ""), (1.01, "a", "xy")]


def main():
    conferir_tela()
    if sys.argv[1:] == ["--conferir"]:
        return
    if sys.argv[1:] == ["--indice"]:
        linhas = (MIDIA / "demo.cast").read_text(encoding="utf-8").splitlines()[1:]
        escrever_no_indice([json.loads(linha) for linha in linhas])
        return
    if not FILEHAUL.is_file():
        sys.exit("falta o binário: rode cargo build --release --locked")
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(1))
    MIDIA.mkdir(parents=True, exist_ok=True)
    temporaria = Path(tempfile.mkdtemp(prefix="filehaul-", dir="/private/tmp"))
    try:
        eventos, recusa = gravar(temporaria)
        cabecalho = {"version": 2, "width": COLUNAS, "height": LINHAS}
        linhas = [cabecalho] + eventos
        (MIDIA / "demo.cast").write_text(
            "".join(json.dumps(linha, ensure_ascii=False) + "\n" for linha in linhas), encoding="utf-8"
        )
        desenhar(eventos, recusa, temporaria)
        escrever_no_indice(eventos)
    finally:
        shutil.rmtree(temporaria, ignore_errors=True)
    print(f"mídia em {MIDIA.relative_to(PROJETO)}; sessão escrita em {INDICE.relative_to(PROJETO)}")


if __name__ == "__main__":
    main()
