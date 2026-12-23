mod apoio;

use apoio::{
    MIB, Pasta, Receptor, criar_arquivo, esperar_ate, exigir_codigo, filehaul, iguais, nomes, texto,
};
use filehaul::bilhete::Bilhete;
use filehaul::canal::{self, Identidade};
use filehaul::integridade::{BLOCO_MINIMO, Divisao, hash_do_bloco, raiz};
use filehaul::quadro::{self, Limite, Quadro};
use rcgen::generate_simple_self_signed;
use rustls::crypto::aws_lc_rs;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::sign::{CertifiedKey, SingleCertAndKey};
use rustls::{ServerConfig, ServerConnection, StreamOwned};
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::{Output, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

const PORTA: u16 = 4560;
const TOKEN: &str = "00112233445566778899aabbccddeeff";

static UM_POR_VEZ: Mutex<()> = Mutex::new(());

fn reservar_porta() -> MutexGuard<'static, ()> {
    UM_POR_VEZ.lock().unwrap_or_else(PoisonError::into_inner)
}

fn enviar(casa: &Path, bilhete: &str, arquivo: &Path) -> Output {
    filehaul(casa)
        .args(["enviar", bilhete, "--espera", "0"])
        .arg(arquivo)
        .output()
        .unwrap()
}

fn trocar_ultimo_digito(texto: &str) -> String {
    let (inicio, ultimo) = texto.split_at(texto.len() - 1);
    let digito = u8::from_str_radix(ultimo, 16).unwrap() ^ 1;
    format!("{inicio}{digito:x}")
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn campo<'a>(linha: &'a str, nome: &str) -> &'a str {
    linha
        .split(' ')
        .find_map(|parte| parte.strip_prefix(nome)?.strip_prefix('='))
        .unwrap()
}

#[test]
fn dois_arquivos_chegam_iguais_ao_mesmo_receptor() {
    let _porta = reservar_porta();
    let pasta = Pasta::nova();
    let (casa, destino, origem) = (
        pasta.subpasta("casa"),
        pasta.subpasta("destino"),
        pasta.subpasta("origem"),
    );
    let mut receptor = Receptor::iniciar(&casa, &destino, PORTA, &[]);

    let primeiro = origem.join("primeiro.bin");
    criar_arquivo(&primeiro, "primeiro", 64 * MIB);
    let saida = enviar(&casa, &receptor.bilhete, &primeiro);
    exigir_codigo(&saida, 0);
    assert!(iguais(&primeiro, &destino.join("primeiro.bin")));

    let linha_emissor = texto(&saida.stdout);
    let linha_receptor = receptor.linha();
    assert!(linha_emissor.starts_with(
        "concluido nome=primeiro.bin bytes=67108864 enviados=67108864 reaproveitados=0 segundos="
    ));
    assert!(linha_receptor.starts_with(
        "concluido nome=primeiro.bin bytes=67108864 enviados=67108864 reaproveitados=0 segundos="
    ));
    assert_eq!(
        campo(linha_emissor.trim_end(), "raiz"),
        campo(&linha_receptor, "raiz")
    );

    let segundo = origem.join("segundo.bin");
    criar_arquivo(&segundo, "segundo", 5 * MIB + 1);
    let mut emissor = filehaul(&casa)
        .args(["enviar", "-", "--nome", "renomeado.bin"])
        .arg(&segundo)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    writeln!(emissor.stdin.take().unwrap(), "{}", receptor.bilhete).unwrap();
    exigir_codigo(&emissor.wait_with_output().unwrap(), 0);
    assert!(iguais(&segundo, &destino.join("renomeado.bin")));

    let vazio = origem.join("vazio.bin");
    criar_arquivo(&vazio, "", 0);
    exigir_codigo(&enviar(&casa, &receptor.bilhete, &vazio), 0);
    assert_eq!(
        nomes(&destino),
        ["primeiro.bin", "renomeado.bin", "vazio.bin"]
    );
    assert_eq!(fs::metadata(destino.join("vazio.bin")).unwrap().len(), 0);
}

#[test]
fn so_o_parcial_existe_durante_o_envio() {
    let _porta = reservar_porta();
    let pasta = Pasta::nova();
    let (casa, destino) = (pasta.subpasta("casa"), pasta.subpasta("destino"));
    let origem = pasta.caminho().join("video.bin");
    criar_arquivo(&origem, "video", 32 * MIB);
    let receptor = Receptor::iniciar(&casa, &destino, PORTA, &[]);

    let mut emissor = filehaul(&casa)
        .args(["enviar", &receptor.bilhete, "--limite", "16M"])
        .arg(&origem)
        .spawn()
        .unwrap();
    let parcial = destino.join("video.bin.filehaul-parcial");
    esperar_ate(Duration::from_secs(20), || {
        fs::metadata(&parcial).is_ok_and(|dados| dados.len() > 0)
    });
    assert_eq!(nomes(&destino), ["video.bin.filehaul-parcial"]);
    assert!(
        emissor.try_wait().unwrap().is_none(),
        "o envio acabou antes da conferência"
    );

    exigir_codigo(&emissor.wait_with_output().unwrap(), 0);
    assert_eq!(nomes(&destino), ["video.bin"]);
    assert!(iguais(&origem, &destino.join("video.bin")));
}

#[test]
fn parcial_maior_que_a_origem_e_cortado() {
    let _porta = reservar_porta();
    let pasta = Pasta::nova();
    let (casa, destino) = (pasta.subpasta("casa"), pasta.subpasta("destino"));
    let origem = pasta.caminho().join("dados.bin");
    criar_arquivo(&origem, "novo", 5 * MIB + 7);
    criar_arquivo(
        &destino.join("dados.bin.filehaul-parcial"),
        "antigo",
        9 * MIB,
    );
    let receptor = Receptor::iniciar(&casa, &destino, PORTA, &[]);

    exigir_codigo(&enviar(&casa, &receptor.bilhete, &origem), 0);
    assert_eq!(nomes(&destino), ["dados.bin"]);
    assert!(iguais(&origem, &destino.join("dados.bin")));
}

#[test]
fn nome_que_ja_existe_fica_intacto() {
    let _porta = reservar_porta();
    let pasta = Pasta::nova();
    let (casa, destino) = (pasta.subpasta("casa"), pasta.subpasta("destino"));
    let origem = pasta.caminho().join("dados.bin");
    criar_arquivo(&origem, "novo", MIB);
    fs::write(destino.join("dados.bin"), "do dono").unwrap();
    let receptor = Receptor::iniciar(&casa, &destino, PORTA, &[]);

    exigir_codigo(&enviar(&casa, &receptor.bilhete, &origem), 3);
    assert_eq!(nomes(&destino), ["dados.bin"]);
    assert_eq!(fs::read(destino.join("dados.bin")).unwrap(), b"do dono");
}

#[test]
fn token_errado_nao_cria_nada() {
    let _porta = reservar_porta();
    let pasta = Pasta::nova();
    let (casa, destino) = (pasta.subpasta("casa"), pasta.subpasta("destino"));
    let origem = pasta.caminho().join("dados.bin");
    criar_arquivo(&origem, "dados", MIB);
    let receptor = Receptor::iniciar(&casa, &destino, PORTA, &[]);

    let saida = enviar(&casa, &trocar_ultimo_digito(&receptor.bilhete), &origem);
    exigir_codigo(&saida, 3);
    assert!(nomes(&destino).is_empty());

    exigir_codigo(&enviar(&casa, &receptor.bilhete, &origem), 0);
    assert!(iguais(&origem, &destino.join("dados.bin")));
}

#[test]
fn opcao_fora_da_faixa_e_nome_longo_sao_recusados() {
    let pasta = Pasta::nova();
    let casa = pasta.subpasta("casa");
    let origem = pasta.caminho().join("dados.bin");
    criar_arquivo(&origem, "dados", 1);
    let bilhete = format!("filehaul1://127.0.0.1:{PORTA}/{}{TOKEN}", "0".repeat(64));

    let longo = "a".repeat(239);
    for (extras, trecho) in [
        (vec!["--conexoes", "17"], "--conexoes"),
        (vec!["--nome", &longo], "238 bytes"),
    ] {
        let saida = filehaul(&casa)
            .args(["enviar", &bilhete])
            .arg(&origem)
            .args(extras)
            .output()
            .unwrap();
        exigir_codigo(&saida, 1);
        assert!(
            texto(&saida.stderr).contains(trecho),
            "{}",
            texto(&saida.stderr)
        );
    }
}

/// Servidor TLS montado sem o código do produto. Devolve o que leu de aplicação e o erro do handshake.
fn servidor_falso(
    certificado: CertificateDer<'static>,
    chave: Vec<u8>,
) -> JoinHandle<(Vec<u8>, Option<String>)> {
    let chave = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(chave));
    let assinante = aws_lc_rs::sign::any_supported_type(&chave).unwrap();
    let par = SingleCertAndKey::from(CertifiedKey::new(vec![certificado], assinante));
    let mut configuracao =
        ServerConfig::builder_with_provider(Arc::new(aws_lc_rs::default_provider()))
            .with_protocol_versions(&[&rustls::version::TLS13])
            .unwrap()
            .with_no_client_auth()
            .with_cert_resolver(Arc::new(par));
    configuracao.alpn_protocols = vec![b"filehaul/1".to_vec()];
    let ouvinte = TcpListener::bind(("127.0.0.1", PORTA)).unwrap();
    thread::spawn(move || {
        let (tcp, _) = ouvinte.accept().unwrap();
        tcp.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        let mut tls = StreamOwned::new(ServerConnection::new(Arc::new(configuracao)).unwrap(), tcp);
        let mut lido = [0; 21];
        let erro = tls.read_exact(&mut lido).err().map(|erro| erro.to_string());
        let mut aplicacao = lido.to_vec();
        if erro.is_some() {
            assert!(tls.conn.is_handshaking(), "o handshake fechou: {erro:?}");
            aplicacao.clear();
            let _ = tls.conn.reader().read_to_end(&mut aplicacao);
        }
        (aplicacao, erro)
    })
}

/// A conexão extra solta o `accept` quando o emissor saiu sem conectar.
fn colher(servidor: JoinHandle<(Vec<u8>, Option<String>)>) -> (Vec<u8>, Option<String>) {
    drop(TcpStream::connect(("127.0.0.1", PORTA)));
    servidor.join().unwrap()
}

#[test]
fn pino_trocado_e_chave_errada_falham_antes_de_byte_de_aplicacao() {
    let _porta = reservar_porta();
    let pasta = Pasta::nova();
    let casa = pasta.subpasta("casa");
    let origem = pasta.caminho().join("dados.bin");
    criar_arquivo(&origem, "dados", MIB);

    let certo = generate_simple_self_signed(vec!["filehaul".to_string()]).unwrap();
    let outro = generate_simple_self_signed(vec!["filehaul".to_string()]).unwrap();
    let certificado = certo.cert.der().clone();
    let pino = hex(blake3::hash(&certificado).as_bytes());
    let bilhete = |pino: &str| format!("filehaul1://127.0.0.1:{PORTA}/{pino}{TOKEN}");

    let servidor = servidor_falso(certificado.clone(), certo.signing_key.serialize_der());
    let saida = enviar(&casa, &bilhete(&trocar_ultimo_digito(&pino)), &origem);
    let (aplicacao, erro) = colher(servidor);
    exigir_codigo(&saida, 1);
    assert!(aplicacao.is_empty());
    assert!(erro.unwrap().contains("alert"));

    let servidor = servidor_falso(certificado.clone(), outro.signing_key.serialize_der());
    let saida = enviar(&casa, &bilhete(&pino), &origem);
    let (aplicacao, erro) = colher(servidor);
    exigir_codigo(&saida, 1);
    assert!(aplicacao.is_empty());
    assert!(erro.unwrap().contains("alert"));

    let servidor = servidor_falso(certificado, certo.signing_key.serialize_der());
    enviar(&casa, &bilhete(&pino), &origem);
    let (aplicacao, erro) = colher(servidor);
    assert_eq!(erro, None, "com pino e chave certos o OLA tem de chegar");
    assert_eq!(hex(&aplicacao), format!("0100000010{TOKEN}"));
}

#[test]
fn receptor_ignora_vivo_entre_quadros() {
    let _porta = reservar_porta();
    let pasta = Pasta::nova();
    let (casa, destino) = (pasta.subpasta("casa"), pasta.subpasta("destino"));
    let receptor = Receptor::iniciar(&casa, &destino, PORTA, &[]);
    let bilhete: Bilhete = receptor.bilhete.parse().unwrap();

    let tcp = TcpStream::connect(("127.0.0.1", PORTA)).unwrap();
    let mut canal = canal::conectar(tcp, bilhete.pino, Duration::from_secs(20)).unwrap();
    let mut corpo = Vec::new();
    let dados = b"conteudo";
    let hash = hash_do_bloco(dados);
    let raiz = raiz(Divisao::nova(8, BLOCO_MINIMO).unwrap(), &[hash]);
    Quadro::Ola {
        token: bilhete.token,
    }
    .escrever(&mut canal)
    .unwrap();
    Quadro::Oferta {
        tamanho: 8,
        bloco: BLOCO_MINIMO,
        nome: "a.txt",
    }
    .escrever(&mut canal)
    .unwrap();
    let aceite = quadro::ler(&mut canal, Limite::SemBloco, &mut corpo).unwrap();
    assert!(matches!(aceite, Quadro::Aceite { .. }));
    for quadro in [
        Quadro::Vivo,
        Quadro::Bloco {
            indice: 0,
            hash,
            dados,
        },
        Quadro::Vivo,
        Quadro::Fim { raiz },
    ] {
        quadro.escrever(&mut canal).unwrap();
    }
    let resposta = quadro::ler(&mut canal, Limite::SemBloco, &mut corpo).unwrap();
    assert_eq!(resposta, Quadro::Concluido { raiz });
    assert_eq!(fs::read(destino.join("a.txt")).unwrap(), dados);
}

#[test]
fn emissor_ignora_vivo_enquanto_espera_resposta() {
    let _porta = reservar_porta();
    let pasta = Pasta::nova();
    let origem = pasta.caminho().join("vazio.bin");
    criar_arquivo(&origem, "", 0);
    let identidade = Identidade::nova().unwrap();
    let (pino, token) = (identidade.pino(), identidade.token);
    let bilhete = Bilhete {
        host: "127.0.0.1".to_string(),
        porta: PORTA,
        pino,
        token,
    };
    let configuracao = canal::configurar_receptor(&identidade).unwrap();
    let ouvinte = TcpListener::bind(("127.0.0.1", PORTA)).unwrap();
    let servidor = thread::spawn(move || {
        let (tcp, _) = ouvinte.accept().unwrap();
        let mut canal = canal::aceitar(tcp, configuracao, Duration::from_secs(20)).unwrap();
        let mut corpo = Vec::new();
        quadro::ler(&mut canal, Limite::SoOla, &mut corpo).unwrap();
        quadro::ler(&mut canal, Limite::SemBloco, &mut corpo).unwrap();
        for quadro in [
            Quadro::Vivo,
            Quadro::Vivo,
            Quadro::Aceite {
                sessao: [0; 16],
                blocos_tenho: 0,
            },
        ] {
            quadro.escrever(&mut canal).unwrap();
        }
        let Quadro::Fim { raiz } = quadro::ler(&mut canal, Limite::SemBloco, &mut corpo).unwrap()
        else {
            panic!("esperava FIM");
        };
        Quadro::Vivo.escrever(&mut canal).unwrap();
        Quadro::Concluido { raiz }.escrever(&mut canal).unwrap();
    });

    let saida = enviar(&pasta.subpasta("casa"), &bilhete.to_string(), &origem);
    drop(TcpStream::connect(("127.0.0.1", PORTA)));
    servidor.join().unwrap();
    exigir_codigo(&saida, 0);
}
