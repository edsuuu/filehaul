#!/usr/bin/env python3
"""Confere spec/vetores/ por uma segunda implementação, só com a biblioteca padrão.

Refaz quadros, ofertas, bilhetes, nomes, a escolha do bloco e a montagem da entrada da raiz.
Não calcula BLAKE3: os hashes de raiz.json são conferidos por outro programa.
"""
import ipaddress
import json
import re
import struct
import sys
from pathlib import Path

VETORES = Path(__file__).resolve().parent / "vetores"
KIB, MIB = 1 << 10, 1 << 20
FIXOS = {
    0x01: ("OLA", "token", 16),
    0x05: ("ENTRAR", "sessao", 16),
    0x07: ("FIM", "raiz", 32),
    0x08: ("CONCLUIDO", "raiz", 32),
}
TIPOS = {nome: tipo for tipo, (nome, _, _) in FIXOS.items()}


class Recusa(Exception):
    def __init__(self, codigo):
        super().__init__(f"recusa {codigo}")
        self.codigo = codigo


class Incompleto(Exception):
    pass


def exigir(condicao, codigo=7):
    if not condicao:
        raise Recusa(codigo)


def texto(dados, codigo):
    try:
        return dados.decode("utf-8")
    except UnicodeDecodeError:
        raise Recusa(codigo) from None


def ler_quadro(entrada, limite):
    if len(entrada) < 5:
        raise Incompleto
    tipo, comprimento = struct.unpack(">BI", entrada[:5])
    if limite == "antes_do_token":
        exigir(tipo == 0x01 and comprimento == 16)
    elif tipo == 0x06:
        exigir(limite == "com_bloco_65536" and comprimento <= 65536 + 40)
    else:
        exigir(comprimento <= 64 * KIB)
    corpo = entrada[5:]
    if len(corpo) < comprimento:
        raise Incompleto
    assert len(corpo) == comprimento, "o vetor tem bytes depois do quadro"

    if tipo in FIXOS:
        nome, campo, tamanho = FIXOS[tipo]
        exigir(comprimento == tamanho)
        return {"tipo": nome, campo: corpo.hex()}
    if tipo == 0x02:
        exigir(comprimento >= 14)
        tamanho, bloco, do_nome = struct.unpack(">QIH", corpo[:14])
        exigir(do_nome == comprimento - 14)
        return {"tipo": "OFERTA", "tamanho": str(tamanho), "bloco": bloco, "nome": texto(corpo[14:], 2)}
    if tipo == 0x03:
        exigir(comprimento == 24)
        return {"tipo": "ACEITE", "sessao": corpo[:16].hex(), "blocos_tenho": str(int.from_bytes(corpo[16:], "big"))}
    if tipo == 0x04:
        exigir(comprimento % 32 == 8 and 1 <= comprimento // 32 <= 1024)
        hashes = [corpo[i:i + 32].hex() for i in range(8, comprimento, 32)]
        return {"tipo": "TENHO", "primeiro": str(int.from_bytes(corpo[:8], "big")), "hashes": hashes}
    if tipo == 0x06:
        exigir(comprimento >= 40)
        return {"tipo": "BLOCO", "indice": str(int.from_bytes(corpo[:8], "big")), "hash": corpo[8:40].hex(), "dados": corpo[40:].hex()}
    if tipo == 0x09:
        exigir(comprimento == 0)
        return {"tipo": "VIVO"}
    exigir(tipo == 0x7F and 2 <= comprimento <= 257)
    return {"tipo": "ERRO", "codigo": int.from_bytes(corpo[:2], "big"), "mensagem": texto(corpo[2:], 7)}


def escrever_quadro(quadro):
    tipo = quadro["tipo"]
    if tipo in TIPOS:
        numero = TIPOS[tipo]
        corpo = bytes.fromhex(quadro[FIXOS[numero][1]])
    elif tipo == "OFERTA":
        nome = quadro["nome"].encode()
        numero, corpo = 0x02, struct.pack(">QIH", int(quadro["tamanho"]), quadro["bloco"], len(nome)) + nome
    elif tipo == "ACEITE":
        numero, corpo = 0x03, bytes.fromhex(quadro["sessao"]) + struct.pack(">Q", int(quadro["blocos_tenho"]))
    elif tipo == "TENHO":
        numero, corpo = 0x04, struct.pack(">Q", int(quadro["primeiro"])) + bytes.fromhex("".join(quadro["hashes"]))
    elif tipo == "BLOCO":
        numero, corpo = 0x06, struct.pack(">Q", int(quadro["indice"])) + bytes.fromhex(quadro["hash"] + quadro["dados"])
    elif tipo == "VIVO":
        numero, corpo = 0x09, b""
    else:
        numero, corpo = 0x7F, struct.pack(">H", quadro["codigo"]) + quadro["mensagem"].encode()
    return struct.pack(">BI", numero, len(corpo)) + corpo


def nome_valido(nome):
    proibido = r'[\x00-\x1f\x7f-\x9f/\\:*?"<>|\u061c\u200b-\u200f\u2028-\u202e\u2060-\u2069\ufeff]'
    reservado = r"(con|prn|aux|nul|com[1-9]|lpt[1-9])(\.|\Z)"
    return (
        1 <= len(nome.encode()) <= 238
        and not re.search(proibido, nome)
        and nome[0] != "."
        and nome[-1] not in " ."
        and not re.search(r"\.filehaul-parcial\Z", nome, re.IGNORECASE | re.ASCII)
        and not re.match(reservado, nome, re.IGNORECASE | re.ASCII)
    )


def conferir_oferta(tamanho, bloco, nome):
    exigir(nome_valido(nome), 2)
    exigir(bloco in [64 * KIB << i for i in range(9)])
    exigir(tamanho <= bloco << 20, 5)


def ler_bilhete(linha):
    forma = r"filehaul1://(?:\[([0-9A-Fa-f:.]+)\]|([A-Za-z0-9.-]+)):([1-9][0-9]{0,4})/([0-9a-f]{64})([0-9a-f]{32})"
    partes = re.fullmatch(forma, linha)
    if not partes or int(partes[3]) > 65535:
        return None
    if partes[1]:
        try:
            ipaddress.IPv6Address(partes[1])
        except ValueError:
            return None
    return {"host": partes[1] or partes[2], "porta": int(partes[3]), "pino": partes[4], "token": partes[5]}


def bloco_padrao(tamanho):
    return next((mib * MIB for mib in (4, 8, 16) if tamanho <= mib * MIB << 20), None)


def resultado(funcao, *argumentos):
    try:
        return funcao(*argumentos)
    except Recusa as recusa:
        return recusa.codigo
    except Incompleto:
        return "incompleto"


def main():
    falhas = []
    total = 0

    def comparar(caso, obtido, esperado):
        nonlocal total
        total += 1
        if obtido != esperado:
            falhas.append(f"{caso}: obtido {obtido!r}, esperado {esperado!r}")

    def abrir(arquivo):
        return json.loads((VETORES / arquivo).read_text(encoding="utf-8"))

    quadros = abrir("quadros.json")
    for vetor in quadros["validos"]:
        comparar(vetor["caso"], ler_quadro(bytes.fromhex(vetor["hex"]), vetor["limite"]), vetor["quadro"])
        comparar(vetor["caso"], escrever_quadro(vetor["quadro"]).hex(), vetor["hex"])
    for vetor in quadros["invalidos"]:
        comparar(vetor["caso"], resultado(ler_quadro, bytes.fromhex(vetor["hex"]), vetor["limite"]), vetor["erro"])
    for vetor in quadros["incompletos"]:
        comparar(vetor["caso"], resultado(ler_quadro, bytes.fromhex(vetor["hex"]), vetor["limite"]), "incompleto")
    for vetor in quadros["ofertas"]:
        comparar(vetor["caso"], resultado(conferir_oferta, int(vetor["tamanho"]), vetor["bloco"], vetor["nome"]), vetor["erro"])

    bilhetes = abrir("bilhete.json")
    for vetor in bilhetes["validos"]:
        campos = {campo: vetor[campo] for campo in ("host", "porta", "pino", "token")}
        comparar(vetor["texto"], ler_bilhete(vetor["texto"]), campos)
    for vetor in bilhetes["invalidos"]:
        comparar(vetor["caso"], ler_bilhete(vetor["texto"]), None)

    nomes = abrir("nomes.json")
    for lista, esperado in (("validos", True), ("invalidos", False)):
        for vetor in nomes[lista]:
            comparar(vetor["caso"], nome_valido(vetor["nome"]), esperado)

    raizes = abrir("raiz.json")
    for vetor in raizes["casos"]:
        tamanho = int(vetor["tamanho"])
        comparar(vetor["caso"], len(vetor["hashes"]), -(-tamanho // vetor["bloco"]))
        entrada = struct.pack(">QI", tamanho, vetor["bloco"]).hex() + "".join(vetor["hashes"])
        comparar(vetor["caso"], entrada, vetor["entrada_da_raiz"])
    for vetor in raizes["bloco_padrao"]:
        comparar(vetor["tamanho"], bloco_padrao(int(vetor["tamanho"])), vetor["bloco"])

    for falha in falhas:
        print(falha, file=sys.stderr)
    print(f"{total - len(falhas)} de {total} conferências passaram")
    return 1 if falhas else 0


if __name__ == "__main__":
    sys.exit(main())
