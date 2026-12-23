mod apoio;

use apoio::{
    MIB, Pasta, Receptor, criar_arquivo, esperar_ate, exigir_codigo, filehaul, iguais, nomes, texto,
};
use serde_json::Value;
use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::net::TcpStream;
use std::os::unix::fs::{MetadataExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Mutex, MutexGuard, PoisonError};

use filehaul::bilhete::Bilhete;
use filehaul::canal::{self, CanalDoEmissor};
use filehaul::integridade::{BLOCO_MINIMO, Divisao, Hash, hash_do_bloco, raiz};
use filehaul::quadro::{self, Limite, Quadro, codigo};
use std::time::{Duration, Instant};

const PORTA: u16 = 4561;
const PRAZO: Duration = Duration::from_secs(30);
const CONEXOES_MAXIMO: usize = 64;
const RSS_MAXIMO_KIB: u64 = 300 << 10;
const OLA_DE_16_MIB: [u8; 5] = [0x01, 1, 0, 0, 0];
const SEGREDO: &[u8] = b"arquivo de fora, do dono";

static UM_POR_VEZ: Mutex<()> = Mutex::new(());

/// Receptor no ar com uma pasta de destino vazia e um arquivo do dono fora dela.
struct Alvo {
    receptor: Receptor,
    bilhete: Bilhete,
    fora: PathBuf,
    destino: PathBuf,
    casa: PathBuf,
    pasta: Pasta,
    _porta: MutexGuard<'static, ()>,
}

impl Alvo {
    fn novo(extras: &[&str]) -> Self {
        let porta = UM_POR_VEZ.lock().unwrap_or_else(PoisonError::into_inner);
        let pasta = Pasta::nova();
        let (casa, destino) = (pasta.subpasta("casa"), pasta.subpasta("destino"));
        let fora = pasta.caminho().join("fora.txt");
        fs::write(&fora, SEGREDO).unwrap();
        let receptor = Receptor::iniciar(&casa, &destino, PORTA, extras);
        Self {
            bilhete: receptor.bilhete.parse().unwrap(),
            receptor,
            fora,
            destino,
            casa,
            pasta,
            _porta: porta,
        }
    }

    /// Insiste porque o receptor só devolve a vaga quando a thread da conexão anterior termina.
    fn conectar(&self) -> CanalDoEmissor {
        let mut canal = None;
        esperar_ate(PRAZO, || {
            let tcp = TcpStream::connect(("127.0.0.1", PORTA)).unwrap();
            canal = canal::conectar(tcp, self.bilhete.pino, PRAZO).ok();
            canal.is_some()
        });
        canal.unwrap()
    }

    fn autorizar(&self) -> CanalDoEmissor {
        let mut canal = self.conectar();
        let token = self.bilhete.token;
        Quadro::Ola { token }.escrever(&mut canal).unwrap();
        canal
    }

    fn ofertar(&self, tamanho: u64, bloco: u32, nome: &str) -> CanalDoEmissor {
        let mut canal = self.autorizar();
        Quadro::Oferta {
            tamanho,
            bloco,
            nome,
        }
        .escrever(&mut canal)
        .unwrap();
        canal
    }

    /// Sessão aberta, pronta para receber blocos.
    fn abrir_sessao(&self, tamanho: u64, nome: &str) -> CanalDoEmissor {
        let mut canal = self.ofertar(tamanho, BLOCO_MINIMO, nome);
        let mut corpo = Vec::new();
        let resposta = quadro::ler(&mut canal, Limite::SemBloco, &mut corpo).unwrap();
        let Quadro::Aceite {
            blocos_tenho: mut faltam,
            ..
        } = resposta
        else {
            panic!("{nome}: {resposta:?}");
        };
        while faltam > 0 {
            match quadro::ler(&mut canal, Limite::SemBloco, &mut corpo).unwrap() {
                Quadro::Tenho { hashes, .. } => faltam -= hashes.len() as u64,
                outro => panic!("{nome}: {outro:?}"),
            }
        }
        canal
    }

    /// Transferência correta de um bloco só.
    fn entregar(&self, nome: &str, dados: &[u8]) {
        let mut canal = self.abrir_sessao(dados.len() as u64, nome);
        let raiz = mandar_bloco_e_fim(&mut canal, dados);
        let mut corpo = Vec::new();
        let resposta = quadro::ler(&mut canal, Limite::SemBloco, &mut corpo).unwrap();
        assert_eq!(resposta, Quadro::Concluido { raiz }, "{nome}");
        assert_eq!(fs::read(self.destino.join(nome)).unwrap(), dados, "{nome}");
    }

    fn enviar(&self, arquivo: &Path) -> Output {
        filehaul(&self.casa)
            .args(["enviar", &self.receptor.bilhete])
            .arg(arquivo)
            .output()
            .unwrap()
    }

    fn exigir_fora_intacto(&self, destino: &[&str]) {
        assert_eq!(nomes(&self.destino), destino);
        assert_eq!(
            nomes(self.pasta.caminho()),
            ["casa", "destino", "fora.txt"],
            "algo foi criado fora do destino"
        );
        assert_eq!(fs::read(&self.fora).unwrap(), SEGREDO);
    }

    fn exigir_memoria_baixa(&self) {
        let saida = Command::new("ps")
            .args(["-o", "rss=", "-p", &self.receptor.processo.id().to_string()])
            .output()
            .unwrap();
        let rss: u64 = texto(&saida.stdout).trim().parse().unwrap();
        println!("RSS do receptor: {} MiB", rss >> 10);
        assert!(rss < RSS_MAXIMO_KIB, "RSS de {rss} KiB");
    }
}

fn mandar_bloco_e_fim(canal: &mut CanalDoEmissor, dados: &[u8]) -> Hash {
    let hash = hash_do_bloco(dados);
    let raiz = raiz(
        Divisao::nova(dados.len() as u64, BLOCO_MINIMO).unwrap(),
        &[hash],
    );
    Quadro::Bloco {
        indice: 0,
        hash,
        dados,
    }
    .escrever(canal)
    .unwrap();
    Quadro::Fim { raiz }.escrever(canal).unwrap();
    raiz
}

/// Exige o `ERRO` e, depois dele, o fechamento em ordem: um reset ou outro quadro reprova.
#[track_caller]
fn exigir_erro(canal: &mut CanalDoEmissor, esperado: u16, caso: &str) {
    let mut corpo = Vec::new();
    match quadro::ler(canal, Limite::SemBloco, &mut corpo) {
        Ok(Quadro::Erro { codigo, .. }) => assert_eq!(codigo, esperado, "{caso}"),
        outro => panic!("{caso}: esperava ERRO {esperado}, veio {outro:?}"),
    }
    exigir_fechamento(canal, caso);
}

#[track_caller]
fn exigir_fechamento(canal: &mut CanalDoEmissor, caso: &str) {
    assert_eq!(canal.read(&mut [0]).unwrap(), 0, "{caso}: sobrou quadro");
}

#[test]
fn entrada_hostil_e_recusada_e_o_receptor_segue_atendendo() {
    let alvo = Alvo::novo(&[]);
    nomes_dos_vetores(&alvo);
    ofertas_grandes_demais(&alvo);
    antes_do_token(&alvo);
    fora_de_hora(&alvo);
    blocos_invalidos(&alvo);
    erro_chega_com_dado_por_ler(&alvo);
    destino_plantado(&alvo);

    let origem = alvo.casa.join("valido.bin");
    criar_arquivo(&origem, "valido", 20 * MIB + 3);
    exigir_codigo(&alvo.enviar(&origem), 0);
    assert!(iguais(&origem, &alvo.destino.join("valido.bin")));
    alvo.exigir_fora_intacto(&["valido.bin"]);
    alvo.exigir_memoria_baixa();
}

fn nomes_dos_vetores(alvo: &Alvo) {
    let vetores: Value = serde_json::from_str(include_str!("../spec/vetores/nomes.json")).unwrap();
    let ler = |lista: &str| -> Vec<String> {
        let casos = vetores[lista].as_array().unwrap();
        assert!(!casos.is_empty());
        casos
            .iter()
            .map(|caso| caso["nome"].as_str().unwrap().to_string())
            .collect()
    };
    for nome in ler("invalidos") {
        let mut canal = alvo.ofertar(1, BLOCO_MINIMO, &nome);
        exigir_erro(&mut canal, codigo::NOME_INVALIDO, &format!("{nome:?}"));
    }
    alvo.exigir_fora_intacto(&[]);
    for nome in ler("validos") {
        alvo.entregar(&nome, nome.as_bytes());
    }
    for nome in ler("validos") {
        fs::remove_file(alvo.destino.join(nome)).unwrap();
    }
    alvo.exigir_fora_intacto(&[]);
}

fn ofertas_grandes_demais(alvo: &Alvo) {
    for (tamanho, bloco, esperado) in [
        (u64::MAX, BLOCO_MINIMO, codigo::GRANDE_DEMAIS),
        (u64::MAX, 16 << 20, codigo::GRANDE_DEMAIS),
        (1 << 50, BLOCO_MINIMO, codigo::GRANDE_DEMAIS),
        ((1 << 44) + 1, 16 << 20, codigo::GRANDE_DEMAIS),
        (1, 0, codigo::QUADRO_INVALIDO),
        (1, 65537, codigo::QUADRO_INVALIDO),
        (1, 32 << 20, codigo::QUADRO_INVALIDO),
    ] {
        let mut canal = alvo.ofertar(tamanho, bloco, "grande.bin");
        exigir_erro(&mut canal, esperado, &format!("{tamanho} em {bloco}"));
    }
    alvo.exigir_fora_intacto(&[]);
}

/// 64 conexões abertas ao mesmo tempo, sem token, declarando corpos grandes.
fn antes_do_token(alvo: &Alvo) {
    let oferta_de_64_kib = [0x02, 0, 1, 0, 0];
    let mut canais: Vec<CanalDoEmissor> = (0..CONEXOES_MAXIMO)
        .map(|numero| {
            let mut canal = alvo.conectar();
            let quadro = if numero % 2 == 0 {
                OLA_DE_16_MIB
            } else {
                oferta_de_64_kib
            };
            canal.write_all(&quadro).unwrap();
            canal
        })
        .collect();
    alvo.exigir_memoria_baixa();
    for canal in &mut canais {
        exigir_erro(canal, codigo::QUADRO_INVALIDO, "antes do token");
    }
    drop(canais);

    let mut canal = alvo.conectar();
    let token = [0; 16];
    Quadro::Ola { token }.escrever(&mut canal).unwrap();
    exigir_erro(&mut canal, codigo::NAO_AUTORIZADO, "token errado");

    let mut sem_tls = TcpStream::connect(("127.0.0.1", PORTA)).unwrap();
    sem_tls.write_all(b"GET / HTTP/1.1\r\n\r\n").unwrap();
    let _ = sem_tls.read_to_end(&mut Vec::new());
    alvo.exigir_fora_intacto(&[]);
}

fn fora_de_hora(alvo: &Alvo) {
    let bloco = Quadro::Bloco {
        indice: 0,
        hash: hash_do_bloco(b"a"),
        dados: b"a",
    };
    let entrar = Quadro::Entrar { sessao: [7; 16] };
    for (quadro, esperado) in [
        (bloco, codigo::QUADRO_INVALIDO),
        (Quadro::Vivo, codigo::QUADRO_INVALIDO),
        (Quadro::Fim { raiz: [0; 32] }, codigo::QUADRO_INVALIDO),
        (entrar, codigo::OCUPADO),
    ] {
        let mut canal = alvo.autorizar();
        quadro.escrever(&mut canal).unwrap();
        exigir_erro(&mut canal, esperado, &format!("{quadro:?} sem OFERTA"));
    }
    for cabecalho in [[0x42, 0, 0, 0, 0], [0x02, 255, 255, 255, 255]] {
        let mut canal = alvo.autorizar();
        canal.write_all(&cabecalho).unwrap();
        exigir_erro(
            &mut canal,
            codigo::QUADRO_INVALIDO,
            &format!("{cabecalho:?}"),
        );
    }
    let desistencia = Quadro::Erro {
        codigo: codigo::ORIGEM_MUDOU,
        mensagem: "desisti",
    };
    let mut canal = alvo.autorizar();
    desistencia.escrever(&mut canal).unwrap();
    assert!(
        !matches!(canal.read(&mut [0]), Ok(1)),
        "ERRO foi respondido no lugar da OFERTA"
    );
    alvo.exigir_fora_intacto(&[]);

    let mut canal = alvo.abrir_sessao(1, "desistencia.bin");
    desistencia.escrever(&mut canal).unwrap();
    assert!(
        !matches!(canal.read(&mut [0]), Ok(1)),
        "ERRO foi respondido na fase de blocos"
    );
    alvo.exigir_fora_intacto(&["desistencia.bin.filehaul-parcial"]);
    limpar_destino(alvo);
}

fn blocos_invalidos(alvo: &Alvo) {
    let dados = vec![7; BLOCO_MINIMO as usize];
    let hash = hash_do_bloco(&dados);
    let bloco = |indice, hash, dados| Quadro::Bloco {
        indice,
        hash,
        dados,
    };
    let curto = &dados[1..];
    for (caso, quadro) in [
        ("índice fora da faixa", bloco(2, hash, &dados)),
        ("índice 2^64-1", bloco(u64::MAX, hash, &dados)),
        ("hash errado", bloco(0, [0; 32], &dados)),
        ("bloco curto", bloco(0, hash_do_bloco(curto), curto)),
        ("último bloco comprido", bloco(1, hash, &dados)),
    ] {
        let mut canal = alvo.abrir_sessao(u64::from(BLOCO_MINIMO) + 1, "bloco.bin");
        quadro.escrever(&mut canal).unwrap();
        exigir_erro(&mut canal, codigo::BLOCO_INVALIDO, caso);
    }
    let parcial = alvo.destino.join("bloco.bin.filehaul-parcial");
    assert_eq!(
        fs::metadata(&parcial).unwrap().len(),
        0,
        "gravou bloco ruim"
    );

    let mut canal = alvo.abrir_sessao(u64::from(BLOCO_MINIMO) + 1, "bloco.bin");
    let comprimento = (BLOCO_MINIMO + 41).to_be_bytes();
    canal
        .write_all(&[&[0x06], &comprimento[..]].concat())
        .unwrap();
    exigir_erro(&mut canal, codigo::QUADRO_INVALIDO, "maior que o bloco");

    let mut canal = alvo.abrir_sessao(u64::from(BLOCO_MINIMO) + 1, "bloco.bin");
    bloco(0, hash, &dados).escrever(&mut canal).unwrap();
    Quadro::Fim { raiz: [0; 32] }.escrever(&mut canal).unwrap();
    exigir_erro(&mut canal, codigo::INCOMPLETO, "falta bloco");

    let mut canal = alvo.abrir_sessao(u64::from(BLOCO_MINIMO), "bloco.bin");
    bloco(0, hash, &dados).escrever(&mut canal).unwrap();
    Quadro::Fim { raiz: [0; 32] }.escrever(&mut canal).unwrap();
    exigir_erro(&mut canal, codigo::RAIZ_DIFERENTE, "raiz diferente");

    alvo.exigir_fora_intacto(&["bloco.bin.filehaul-parcial"]);
    limpar_destino(alvo);
}

/// O emissor só lê a resposta depois de escrever 32 MiB que o receptor não quer mais.
fn erro_chega_com_dado_por_ler(alvo: &Alvo) {
    let mut canal = alvo.abrir_sessao(1 << 30, "insistente.bin");
    let dados = vec![0; BLOCO_MINIMO as usize];
    for _ in 0..512 {
        Quadro::Bloco {
            indice: 0,
            hash: [0; 32],
            dados: &dados,
        }
        .escrever(&mut canal)
        .unwrap();
    }
    exigir_erro(&mut canal, codigo::BLOCO_INVALIDO, "dado por ler");
    limpar_destino(alvo);
}

fn destino_plantado(alvo: &Alvo) {
    let final_ = alvo.destino.join("alvo.bin");
    let parcial = alvo.destino.join("alvo.bin.filehaul-parcial");
    let inexistente = alvo.pasta.caminho().join("inexistente.txt");
    let recusar = |caso: &str, esperado: u16, plantado: &Path| {
        let mut canal = alvo.ofertar(3, BLOCO_MINIMO, "alvo.bin");
        exigir_erro(&mut canal, esperado, caso);
        let nome = plantado.file_name().unwrap().to_str().unwrap();
        alvo.exigir_fora_intacto(&[nome]);
    };

    for apontado in [&alvo.fora, &inexistente] {
        for (plantado, esperado) in [(&final_, codigo::JA_EXISTE), (&parcial, codigo::INTERNO)] {
            symlink(apontado, plantado).unwrap();
            recusar("symlink", esperado, plantado);
            assert_eq!(fs::read_link(plantado).unwrap(), *apontado);
            fs::remove_file(plantado).unwrap();
        }
    }

    let criado = Command::new("mkfifo").arg(&parcial).status().unwrap();
    assert!(criado.success());
    recusar("FIFO no parcial", codigo::INTERNO, &parcial);
    fs::remove_file(&parcial).unwrap();

    fs::create_dir(&parcial).unwrap();
    recusar("pasta no parcial", codigo::INTERNO, &parcial);
    fs::remove_dir(&parcial).unwrap();

    fs::write(&final_, "do dono").unwrap();
    recusar("nome final existente", codigo::JA_EXISTE, &final_);
    assert_eq!(fs::read(&final_).unwrap(), b"do dono");
    fs::remove_file(&final_).unwrap();

    fs::hard_link(&alvo.fora, &parcial).unwrap();
    alvo.entregar("alvo.bin", b"novo");
    alvo.exigir_fora_intacto(&["alvo.bin"]);
    assert_eq!(fs::metadata(&alvo.fora).unwrap().nlink(), 1);
    fs::remove_file(&final_).unwrap();

    let mut canal = alvo.abrir_sessao(4, "alvo.bin");
    let mut segundo = alvo.ofertar(4, BLOCO_MINIMO, "alvo.bin");
    exigir_erro(&mut segundo, codigo::OCUPADO, "sessão com o mesmo nome");
    fs::write(&final_, "do dono").unwrap();
    mandar_bloco_e_fim(&mut canal, b"novo");
    exigir_erro(&mut canal, codigo::JA_EXISTE, "nome criado durante o envio");
    assert_eq!(fs::read(&final_).unwrap(), b"do dono");
    alvo.exigir_fora_intacto(&["alvo.bin", "alvo.bin.filehaul-parcial"]);
    limpar_destino(alvo);
}

fn limpar_destino(alvo: &Alvo) {
    for nome in nomes(&alvo.destino) {
        fs::remove_file(alvo.destino.join(nome)).unwrap();
    }
}

#[test]
fn conexao_acima_do_teto_e_fechada_sem_resposta() {
    let alvo = Alvo::novo(&[]);
    let canais: Vec<CanalDoEmissor> = (0..CONEXOES_MAXIMO).map(|_| alvo.autorizar()).collect();
    let mut excedente = TcpStream::connect(("127.0.0.1", PORTA)).unwrap();
    // Menos que os 10 s do OLA: sem o teto, é aquele prazo que fecharia a conexão.
    excedente
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    assert_eq!(excedente.read(&mut [0]).unwrap(), 0);

    drop(canais);
    alvo.entregar("depois.bin", b"cabe");
}

/// O prazo até o OLA é no total: quem pinga um byte por vez não ganha mais tempo.
#[test]
fn conexao_sem_ola_cai_em_10_segundos() {
    let alvo = Alvo::novo(&[]);
    let inicio = Instant::now();
    let mut calada = TcpStream::connect(("127.0.0.1", PORTA)).unwrap();
    let mut lenta = alvo.conectar();
    let passo = Duration::from_millis(700);
    lenta.sock.set_read_timeout(Some(passo)).unwrap();
    let mut mandados = 0;
    for byte in [&[0x01, 0, 0, 0, 16][..], &alvo.bilhete.token].concat() {
        if lenta.write_all(&[byte]).is_err() {
            break;
        }
        mandados += 1;
        match lenta.read(&mut [0]) {
            Err(erro) if matches!(erro.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            _ => break,
        }
    }
    let demora = inicio.elapsed();
    assert!(mandados < 21, "o OLA inteiro passou em {demora:?}");
    assert!(demora >= Duration::from_secs(9), "caiu cedo: {demora:?}");

    calada.set_read_timeout(Some(PRAZO)).unwrap();
    assert!(!matches!(calada.read(&mut [0]), Ok(1)));
    assert!(inicio.elapsed() < Duration::from_secs(20));
    alvo.entregar("depois.bin", b"cabe");
}

#[test]
fn max_tamanho_recusa_antes_de_criar_arquivo() {
    let alvo = Alvo::novo(&["--max-tamanho", "1K"]);
    let mut canal = alvo.ofertar(1025, BLOCO_MINIMO, "grande.bin");
    exigir_erro(&mut canal, codigo::GRANDE_DEMAIS, "1025 bytes");
    alvo.exigir_fora_intacto(&[]);
    alvo.entregar("cabe.bin", &[1; 1024]);
}

#[test]
fn sobrescrever_troca_so_arquivo_comum() {
    let alvo = Alvo::novo(&["--sobrescrever"]);
    let final_ = alvo.destino.join("alvo.bin");

    fs::hard_link(&alvo.fora, &final_).unwrap();
    alvo.entregar("alvo.bin", b"novo");
    alvo.entregar("alvo.bin", b"maior que antes");
    alvo.exigir_fora_intacto(&["alvo.bin"]);
    fs::remove_file(&final_).unwrap();

    symlink(&alvo.fora, &final_).unwrap();
    let mut canal = alvo.ofertar(4, BLOCO_MINIMO, "alvo.bin");
    exigir_erro(&mut canal, codigo::JA_EXISTE, "symlink no nome final");
    alvo.exigir_fora_intacto(&["alvo.bin"]);
    fs::remove_file(&final_).unwrap();

    fs::create_dir(&final_).unwrap();
    let mut canal = alvo.ofertar(4, BLOCO_MINIMO, "alvo.bin");
    exigir_erro(&mut canal, codigo::JA_EXISTE, "pasta no nome final");
    fs::remove_dir(&final_).unwrap();

    let mut canal = alvo.abrir_sessao(4, "alvo.bin");
    symlink(&alvo.fora, &final_).unwrap();
    mandar_bloco_e_fim(&mut canal, b"novo");
    exigir_erro(&mut canal, codigo::JA_EXISTE, "symlink durante o envio");
    assert_eq!(fs::read_link(&final_).unwrap(), alvo.fora);
    alvo.exigir_fora_intacto(&["alvo.bin", "alvo.bin.filehaul-parcial"]);
}

#[test]
fn iniciar_nao_deixa_arquivo_de_teste() {
    let alvo = Alvo::novo(&[]);
    alvo.exigir_fora_intacto(&[]);
}

#[cfg(target_os = "macos")]
struct Volume(PathBuf);

#[cfg(target_os = "macos")]
impl Volume {
    fn exfat(pasta: &Path) -> Self {
        let imagem = pasta.join("volume.dmg");
        let montagem = pasta.join("volume");
        fs::create_dir(&montagem).unwrap();
        hdiutil(
            &["create", "-size", "24m", "-fs", "ExFAT", "-volname"],
            &[Path::new("FILEHAUL"), &imagem],
        );
        hdiutil(
            &["attach", "-nobrowse", "-mountpoint"],
            &[&montagem, &imagem],
        );
        Self(montagem)
    }
}

#[cfg(target_os = "macos")]
impl Drop for Volume {
    fn drop(&mut self) {
        let _ = Command::new("hdiutil")
            .args(["detach", "-quiet", "-force"])
            .arg(&self.0)
            .status();
    }
}

#[cfg(target_os = "macos")]
fn hdiutil(argumentos: &[&str], caminhos: &[&Path]) {
    let saida = Command::new("hdiutil")
        .args(argumentos)
        .args(caminhos)
        .output()
        .unwrap();
    exigir_codigo(&saida, 0);
}

#[cfg(target_os = "macos")]
#[test]
fn volume_sem_hard_link_so_recebe_com_sobrescrever() {
    let _porta = UM_POR_VEZ.lock().unwrap_or_else(PoisonError::into_inner);
    let pasta = Pasta::nova();
    let casa = pasta.subpasta("casa");
    let volume = Volume::exfat(pasta.caminho());
    let destino = volume.0.join("destino");
    fs::create_dir(&destino).unwrap();

    let mut processo = filehaul(&casa)
        .arg("receber")
        .arg(&destino)
        .args(["--escutar", &format!("127.0.0.1:{PORTA}")])
        .spawn()
        .unwrap();
    let mut antes = [0; 1];
    let lidos = processo.stdout.as_mut().unwrap().read(&mut antes).unwrap();
    if lidos > 0 {
        apoio::matar(&mut processo);
        panic!("imprimiu o bilhete num volume sem hard link");
    }
    let saida = processo.wait_with_output().unwrap();
    exigir_codigo(&saida, 1);
    let motivo = texto(&saida.stderr);
    assert!(motivo.contains("hard link"), "{motivo}");
    assert!(motivo.contains("--sobrescrever"), "{motivo}");
    assert!(nomes(&destino).is_empty());

    let receptor = Receptor::iniciar(&casa, &destino, PORTA, &["--sobrescrever"]);
    let origem = pasta.caminho().join("dados.bin");
    let enviar = || {
        filehaul(&casa)
            .args(["enviar", &receptor.bilhete])
            .arg(&origem)
            .output()
            .unwrap()
    };
    for semente in ["primeiro", "segundo"] {
        criar_arquivo(&origem, semente, 5 * MIB + 1);
        exigir_codigo(&enviar(), 0);
        assert!(iguais(&origem, &destino.join("dados.bin")));
    }

    let entregue = fs::read(destino.join("dados.bin")).unwrap();
    criar_arquivo(&origem, "não cabe", 32 * MIB);
    let saida = enviar();
    exigir_codigo(&saida, 3);
    let motivo = texto(&saida.stderr);
    assert!(motivo.contains("código 6"), "{motivo}");
    assert!(destino.join("dados.bin.filehaul-parcial").exists());
    assert_eq!(fs::read(destino.join("dados.bin")).unwrap(), entregue);
}
