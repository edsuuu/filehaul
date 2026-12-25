#!/usr/bin/env python3
"""Confere site/ sem navegador: links e arquivos locais, alt, recurso externo, movimento reduzido, contraste e números.

Uso: python3 tools/conferir_site.py [PASTA_DO_PROJETO]. Sai com 1 e lista cada problema.
"""
import re
import sys
from html.parser import HTMLParser
from pathlib import Path

# Pares (texto, fundo) que o CSS pode usar. Cor de texto nova entra aqui ou a conferência falha.
PARES = [
    ("ground-text", "ground"), ("ground-soft", "ground"), ("ground-accent", "ground"), ("ground", "ground-accent"),
    ("ink", "paper"), ("ink-soft", "paper"), ("paper", "ink"), ("ink", "yellow"),
    ("band-text", "band"), ("band-soft", "band"), ("yellow", "band"),
    ("plain-text", "plain"), ("plain-soft", "plain"), ("plain-accent", "plain"),
    ("screen-text", "screen"), ("screen-soft", "screen"), ("yellow", "screen"),
]
REPOSITORIO = "https://github.com/edsuuu/filehaul/"
# Atributos que fazem o navegador buscar alguma coisa.
CARREGA = {("link", "href"), ("script", "src"), ("img", "src"), ("video", "src"), ("video", "poster"),
           ("source", "src"), ("source", "srcset"), ("img", "srcset"), ("iframe", "src"), ("use", "href")}


class Pagina(HTMLParser):
    def __init__(self):
        super().__init__()
        self.referencias, self.ids, self.sem_alt, self.medidos = [], set(), [], []
        self._medindo = None

    def handle_starttag(self, tag, atributos):
        atributos = dict(atributos)
        if "id" in atributos:
            self.ids.add(atributos["id"])
        if tag == "img" and "alt" not in atributos:
            self.sem_alt.append(atributos.get("src"))
        for nome in ("href", "src", "poster", "srcset"):
            if atributos.get(nome):
                carrega = (tag, nome) in CARREGA and atributos.get("rel") != "canonical"
                self.referencias.append((atributos[nome], carrega))
        if "data-medido" in atributos:
            self._medindo = [tag, ""]

    def handle_data(self, texto):
        if self._medindo:
            self._medindo[1] += texto

    def handle_endtag(self, tag):
        if self._medindo and self._medindo[0] == tag:
            self.medidos.append(self._medindo[1].strip())
            self._medindo = None


def luminancia(cor):
    canais = [int(cor[i:i + 2], 16) / 255 for i in (1, 3, 5)]
    r, g, b = [c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4 for c in canais]
    return 0.2126 * r + 0.7152 * g + 0.0722 * b


def contraste(a, b):
    claro, escuro = sorted((luminancia(a), luminancia(b)), reverse=True)
    return (claro + 0.05) / (escuro + 0.05)


def conferir(projeto):
    projeto = Path(projeto).resolve()
    site = projeto / "site"
    erros = []
    paginas = sorted(site.glob("*.html"))
    folhas = sorted(site.glob("*.css"))
    if not (site / "index.html").is_file() or not folhas:
        return ["faltam site/index.html e site/style.css"]

    def local(origem, alvo, ids):
        if alvo.startswith("#"):
            if alvo[1:] not in ids:
                erros.append(f"{origem.name}: âncora sem destino: {alvo}")
            return
        arquivo = origem.parent / alvo.split("#")[0].split("?")[0]
        if not arquivo.is_file():
            erros.append(f"{origem.name}: arquivo local inexistente: {alvo}")
        elif site not in arquivo.resolve().parents:
            erros.append(f"{origem.name}: aponta para fora de site/: {alvo}")

    numeros = (projeto / "docs" / "comparacao.md").read_text(encoding="utf-8")
    for caminho in paginas:
        pagina = Pagina()
        pagina.feed(caminho.read_text(encoding="utf-8"))
        erros += [f"{caminho.name}: imagem sem alt: {src}" for src in pagina.sem_alt]
        for alvo, carrega in pagina.referencias:
            if alvo.startswith("data:"):
                continue
            if re.match(r"(https?:)?//", alvo):
                if carrega:
                    erros.append(f"{caminho.name}: recurso externo: {alvo}")
                elif alvo.startswith(REPOSITORIO):
                    # O repositório ainda não está no ar: o que o link promete precisa existir aqui.
                    partes = re.match(r"(?:blob|tree)/main/([^#?]+)", alvo[len(REPOSITORIO):])
                    if partes and not (projeto / partes.group(1)).exists():
                        erros.append(f"{caminho.name}: o repositório não tem {partes.group(1)}")
            else:
                local(caminho, alvo, pagina.ids)
        for medido in pagina.medidos:
            if not re.search(rf"(?<![\d,]){re.escape(medido)}(?![\d,])", numeros):
                erros.append(f"{caminho.name}: número que não está em docs/comparacao.md: {medido!r}")

    css = "\n".join(f.read_text(encoding="utf-8") for f in folhas)
    css = re.sub(r"/\*.*?\*/", "", css, flags=re.S)
    if "@import" in css:
        erros.append("CSS com @import")
    for folha in folhas:
        for alvo in re.findall(r"url\(\s*[\"']?([^\"')]+)", folha.read_text(encoding="utf-8")):
            if re.match(r"(https?:)?//", alvo):
                erros.append(f"{folha.name}: recurso externo: {alvo}")
            elif not alvo.startswith(("#", "data:")):
                local(folha, alvo, set())
    if "prefers-reduced-motion" not in css:
        erros.append("o CSS não trata prefers-reduced-motion")

    tokens = {}
    for nome, valor in re.findall(r"--([\w-]+)\s*:\s*([^;}]+)", css):
        cores = re.fullmatch(r"light-dark\(\s*(#[0-9a-fA-F]{6})\s*,\s*(#[0-9a-fA-F]{6})\s*\)", valor.strip())
        if cores:
            tokens[nome] = cores.groups()
        elif re.fullmatch(r"#[0-9a-fA-F]{6}", valor.strip()):
            tokens[nome] = (valor.strip(), valor.strip())
    for texto, fundo in PARES:
        if texto not in tokens or fundo not in tokens:
            erros.append(f"token de cor ausente: --{texto} ou --{fundo}")
            continue
        for tema, a, b in zip(("claro", "escuro"), tokens[texto], tokens[fundo]):
            if contraste(a, b) < 4.5:
                erros.append(f"contraste {contraste(a, b):.2f} no tema {tema}: --{texto} sobre --{fundo}")
    # --text, --soft, --accent e --surface apontam, em cada superfície, para um token da lista.
    textos = {texto for texto, _ in PARES} | {"text", "soft", "accent", "surface"}
    for nome, alvo in re.findall(r"--(text|soft|accent|surface)\s*:\s*var\(--([\w-]+)\)", css):
        if not any(alvo in par for par in PARES):
            erros.append(f"--{nome} aponta para --{alvo}, fora dos pares conferidos")
    for valor in re.findall(r"(?<![-\w])color\s*:\s*([^;}]+)", css):
        usado = re.fullmatch(r"var\(--([\w-]+)\)", valor.strip())
        if valor.strip() != "inherit" and (not usado or usado.group(1) not in textos):
            erros.append(f"cor de texto fora dos pares conferidos: color: {valor.strip()}")
    return erros


if __name__ == "__main__":
    problemas = conferir(sys.argv[1] if len(sys.argv) > 1 else Path(__file__).parent.parent)
    for problema in problemas:
        print(problema)
    if problemas:
        sys.exit(1)
    print("site conferido")
