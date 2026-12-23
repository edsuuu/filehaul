use filehaul::bilhete::{Bilhete, de_hex, para_hex};
use filehaul::integridade::{BLOCO_MAXIMO, Divisao, hash_do_bloco, raiz};
use filehaul::nome;
use filehaul::quadro::{self, CORPO_MAXIMO, Falha, Limite, Quadro, conferir_oferta};
use serde_json::{Value, json};
use std::fs;
use std::path::Path;

const ENTRADAS_ALEATORIAS: usize = 100_000;

fn ler_vetores(arquivo: &str) -> Value {
    let caminho = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("spec/vetores")
        .join(arquivo);
    serde_json::from_str(&fs::read_to_string(caminho).unwrap()).unwrap()
}

fn lista<'a>(valor: &'a Value, campo: &str) -> &'a [Value] {
    let itens = valor[campo].as_array().unwrap();
    assert!(!itens.is_empty(), "{campo} vazio");
    itens
}

fn texto<'a>(valor: &'a Value, campo: &str) -> &'a str {
    valor[campo].as_str().unwrap()
}

/// Inteiro de 64 bits, que nos vetores é texto decimal.
fn inteiro(valor: &Value, campo: &str) -> u64 {
    texto(valor, campo).parse().unwrap()
}

fn bloco(valor: &Value) -> u32 {
    valor["bloco"].as_u64().unwrap().try_into().unwrap()
}

fn bytes(valor: &Value) -> Vec<u8> {
    de_hex(texto(valor, "hex")).unwrap()
}

fn limite(valor: &Value) -> Limite {
    match texto(valor, "limite") {
        "antes_do_token" => Limite::SoOla,
        "sem_bloco" => Limite::SemBloco,
        "com_bloco_65536" => Limite::ComBloco(65536),
        outro => panic!("limite desconhecido: {outro}"),
    }
}

fn corpo_maximo(limite: Limite) -> usize {
    match limite {
        Limite::SoOla => 16,
        Limite::SemBloco => CORPO_MAXIMO,
        Limite::ComBloco(bloco) => CORPO_MAXIMO.max(bloco as usize + 40),
    }
}

fn descrever(quadro: &Quadro) -> Value {
    match quadro {
        Quadro::Ola { token } => json!({"tipo": "OLA", "token": para_hex(token)}),
        Quadro::Oferta {
            tamanho,
            bloco,
            nome,
        } => {
            json!({"tipo": "OFERTA", "tamanho": tamanho.to_string(), "bloco": bloco, "nome": nome})
        }
        Quadro::Aceite {
            sessao,
            blocos_tenho,
        } => {
            json!({"tipo": "ACEITE", "sessao": para_hex(sessao), "blocos_tenho": blocos_tenho.to_string()})
        }
        Quadro::Tenho { primeiro, hashes } => {
            let hashes: Vec<String> = hashes.iter().map(|hash| para_hex(hash)).collect();
            json!({"tipo": "TENHO", "primeiro": primeiro.to_string(), "hashes": hashes})
        }
        Quadro::Entrar { sessao } => json!({"tipo": "ENTRAR", "sessao": para_hex(sessao)}),
        Quadro::Bloco {
            indice,
            hash,
            dados,
        } => {
            json!({"tipo": "BLOCO", "indice": indice.to_string(), "hash": para_hex(hash), "dados": para_hex(dados)})
        }
        Quadro::Fim { raiz } => json!({"tipo": "FIM", "raiz": para_hex(raiz)}),
        Quadro::Concluido { raiz } => json!({"tipo": "CONCLUIDO", "raiz": para_hex(raiz)}),
        Quadro::Vivo => json!({"tipo": "VIVO"}),
        Quadro::Erro { codigo, mensagem } => {
            json!({"tipo": "ERRO", "codigo": codigo, "mensagem": mensagem})
        }
    }
}

#[test]
fn quadros_validos_vao_e_voltam() {
    for vetor in lista(&ler_vetores("quadros.json"), "validos") {
        let original = bytes(vetor);
        let mut leitor = original.as_slice();
        let mut corpo = Vec::new();
        let quadro = quadro::ler(&mut leitor, limite(vetor), &mut corpo)
            .unwrap_or_else(|falha| panic!("{}: {falha}", vetor["caso"]));
        assert!(leitor.is_empty(), "{}", vetor["caso"]);
        assert_eq!(descrever(&quadro), vetor["quadro"], "{}", vetor["caso"]);
        let mut escrito = Vec::new();
        quadro.escrever(&mut escrito).unwrap();
        assert_eq!(escrito, original, "{}", vetor["caso"]);
    }
}

#[test]
fn quadros_invalidos_sao_recusados_com_o_codigo_certo() {
    for vetor in lista(&ler_vetores("quadros.json"), "invalidos") {
        let mut corpo = Vec::new();
        match quadro::ler(&mut bytes(vetor).as_slice(), limite(vetor), &mut corpo) {
            Err(Falha::Recusa(recusa)) => {
                assert_eq!(json!(recusa.codigo), vetor["erro"], "{}", vetor["caso"]);
            }
            outro => panic!("{}: {outro:?}", vetor["caso"]),
        }
    }
}

#[test]
fn quadro_incompleto_e_conexao_caida() {
    for vetor in lista(&ler_vetores("quadros.json"), "incompletos") {
        let mut corpo = Vec::new();
        let lido = quadro::ler(&mut bytes(vetor).as_slice(), limite(vetor), &mut corpo);
        assert!(
            matches!(lido, Err(Falha::Rede(_))),
            "{}: {lido:?}",
            vetor["caso"]
        );
    }
}

#[test]
fn ofertas_seguem_os_limites() {
    for vetor in lista(&ler_vetores("quadros.json"), "ofertas") {
        let codigo = conferir_oferta(
            inteiro(vetor, "tamanho"),
            bloco(vetor),
            texto(vetor, "nome"),
        )
        .err()
        .map(|recusa| recusa.codigo);
        assert_eq!(json!(codigo), vetor["erro"], "{}", vetor["caso"]);
    }
}

#[test]
fn bilhetes() {
    let vetores = ler_vetores("bilhete.json");
    for vetor in lista(&vetores, "validos") {
        let original = texto(vetor, "texto");
        let Ok(bilhete) = original.parse::<Bilhete>() else {
            panic!("devia aceitar {original}");
        };
        assert_eq!(bilhete.host, vetor["host"]);
        assert_eq!(json!(bilhete.porta), vetor["porta"]);
        assert_eq!(para_hex(&bilhete.pino), vetor["pino"]);
        assert_eq!(para_hex(&bilhete.token), vetor["token"]);
        assert_eq!(bilhete.to_string(), original);
    }
    for vetor in lista(&vetores, "invalidos") {
        assert!(
            texto(vetor, "texto").parse::<Bilhete>().is_err(),
            "{}",
            vetor["caso"]
        );
    }
}

#[test]
fn nomes() {
    let vetores = ler_vetores("nomes.json");
    for vetor in lista(&vetores, "validos") {
        assert_eq!(
            nome::validar(texto(vetor, "nome")),
            Ok(()),
            "{}",
            vetor["caso"]
        );
    }
    for vetor in lista(&vetores, "invalidos") {
        assert!(
            nome::validar(texto(vetor, "nome")).is_err(),
            "{}",
            vetor["caso"]
        );
    }
}

#[test]
fn raizes() {
    let vetores = ler_vetores("raiz.json");
    for vetor in lista(&vetores, "casos") {
        let tamanho = inteiro(vetor, "tamanho");
        let divisao = Divisao::nova(tamanho, bloco(vetor)).unwrap();
        let dados: Vec<u8> = (0..tamanho).map(|posicao| (posicao % 251) as u8).collect();
        let hashes: Vec<_> = dados
            .chunks(divisao.bloco() as usize)
            .map(hash_do_bloco)
            .collect();
        let entrada = [
            &tamanho.to_be_bytes()[..],
            &divisao.bloco().to_be_bytes(),
            hashes.as_flattened(),
        ]
        .concat();
        let calculado = json!({
            "caso": vetor["caso"],
            "tamanho": tamanho.to_string(),
            "bloco": divisao.bloco(),
            "hashes": hashes.iter().map(|hash| para_hex(hash)).collect::<Vec<_>>(),
            "entrada_da_raiz": para_hex(&entrada),
            "raiz": para_hex(&hash_do_bloco(&entrada)),
        });
        assert_eq!(calculado, *vetor);
        assert_eq!(para_hex(&raiz(divisao, &hashes)), texto(vetor, "raiz"));
        assert_eq!(hashes.len() as u64, divisao.blocos());
    }
    for vetor in lista(&vetores, "bloco_padrao") {
        let escolhido = Divisao::escolher(inteiro(vetor, "tamanho"))
            .ok()
            .map(|divisao| divisao.bloco());
        assert_eq!(json!(escolhido), vetor["bloco"], "{}", vetor["tamanho"]);
    }
}

/// Metade das entradas é ruído com cabeçalho plausível; a outra metade é um vetor válido com bytes trocados,
/// senão quase tudo morreria no cabeçalho. O que passar tem de voltar aos mesmos bytes.
#[test]
fn cem_mil_entradas_pseudoaleatorias_nao_derrubam_o_decodificador() {
    let modelos: Vec<Vec<u8>> = lista(&ler_vetores("quadros.json"), "validos")
        .iter()
        .map(bytes)
        .collect();
    let limites = [
        Limite::SoOla,
        Limite::SemBloco,
        Limite::ComBloco(65536),
        Limite::ComBloco(BLOCO_MAXIMO),
    ];
    let mut acaso = blake3::Hasher::new()
        .update(b"filehaul/1 vetores")
        .finalize_xof();
    let mut sortear = |limite: usize| {
        let mut numero = [0; 8];
        acaso.fill(&mut numero);
        (u64::from_le_bytes(numero) % limite as u64) as usize
    };
    let ruido = {
        let mut bytes = vec![0; 256 << 10];
        blake3::Hasher::new().finalize_xof().fill(&mut bytes);
        bytes
    };
    let mut corpos = [const { Vec::new() }; 4];
    let (mut lidos, mut recusados, mut incompletos) = (0, 0, 0);

    for _ in 0..ENTRADAS_ALEATORIAS {
        let mut entrada;
        if sortear(2) == 0 {
            let tipo = [1, 2, 3, 4, 5, 6, 7, 8, 9, 0x7F, sortear(256) as u8][sortear(11)];
            let comprimento = match sortear(4) {
                0 => sortear(64),
                1 => sortear(70 << 10),
                2 => sortear(BLOCO_MAXIMO as usize + 100),
                _ => sortear(1 << 32),
            };
            let presente = comprimento.min(sortear(80 << 10));
            let inicio = sortear(ruido.len() - presente);
            entrada = vec![tipo];
            entrada.extend((comprimento as u32).to_be_bytes());
            entrada.extend(&ruido[inicio..inicio + presente]);
        } else {
            entrada = modelos[sortear(modelos.len())].clone();
            for _ in 0..sortear(4) {
                let posicao = sortear(entrada.len());
                entrada[posicao] = sortear(256) as u8;
            }
        }

        let escolhido = sortear(limites.len());
        let limite = limites[escolhido];
        let corpo = &mut corpos[escolhido];
        let mut leitor = entrada.as_slice();
        match quadro::ler(&mut leitor, limite, corpo) {
            Ok(quadro) => {
                if let Quadro::Oferta {
                    tamanho,
                    bloco,
                    nome,
                } = quadro
                {
                    let _ = conferir_oferta(tamanho, bloco, nome);
                }
                let mut escrito = Vec::new();
                quadro.escrever(&mut escrito).unwrap();
                assert_eq!(escrito, entrada[..entrada.len() - leitor.len()]);
                lidos += 1;
            }
            Err(Falha::Recusa(_)) => recusados += 1,
            Err(Falha::Rede(_)) => incompletos += 1,
        }
        assert!(
            corpo.capacity() <= corpo_maximo(limite),
            "{limite:?} reservou {} bytes",
            corpo.capacity()
        );
    }
    println!("lidos={lidos} recusados={recusados} incompletos={incompletos}");
    assert!(lidos > 10_000 && recusados > 10_000 && incompletos > 1_000);
}
