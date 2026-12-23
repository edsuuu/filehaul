mod apoio;

use apoio::{
    MIB, Pasta, Receptor, criar_arquivo, esperar_ate, exigir_codigo, filehaul, iguais, matar,
    nomes, texto,
};
use filehaul::bilhete::Bilhete;
use filehaul::canal::{self, CanalDoEmissor, CanalDoReceptor, Identidade};
use filehaul::integridade::{BLOCO_MINIMO, BLOCO_PADRAO, Divisao, Hash, hash_do_bloco, raiz};
use filehaul::quadro::{self, Limite, Quadro, codigo};
use filehaul::{Resumo, emissor, receptor};
use std::fs::{self, File, OpenOptions};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::os::unix::fs::{FileExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Output};
use std::sync::mpsc;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const PORTA: u16 = 4562;
const PORTA_DA_BIBLIOTECA: u16 = 4563;
const PRAZO: Duration = Duration::from_secs(30);
const BLOCO: usize = BLOCO_PADRAO as usize;

static UM_POR_VEZ: Mutex<()> = Mutex::new(());
static AVISOS: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn reservar_porta() -> MutexGuard<'static, ()> {
    UM_POR_VEZ.lock().unwrap_or_else(PoisonError::into_inner)
}

fn guardar_aviso(aviso: &str) {
    AVISOS.lock().unwrap().push(aviso.to_string());
}

/// O binário recebendo, com uma pasta de origem e uma de destino vazias.
struct Cena {
    receptor: Receptor,
    origem: PathBuf,
    destino: PathBuf,
    casa: PathBuf,
    _pasta: Pasta,
    _porta: MutexGuard<'static, ()>,
}

impl Cena {
    fn nova(extras: &[&str]) -> Self {
        let porta = reservar_porta();
        let pasta = Pasta::nova();
        let (casa, destino) = (pasta.subpasta("casa"), pasta.subpasta("destino"));
        Self {
            receptor: Receptor::iniciar(&casa, &destino, PORTA, extras),
            origem: pasta.subpasta("origem"),
            destino,
            casa,
            _pasta: pasta,
            _porta: porta,
        }
    }

    fn criar(&self, nome: &str, semente: &str, tamanho: usize) -> PathBuf {
        let caminho = self.origem.join(nome);
        criar_arquivo(&caminho, semente, tamanho);
        caminho
    }

    fn iniciar_envio(&self, arquivo: &Path, extras: &[&str]) -> Child {
        filehaul(&self.casa)
            .args(["enviar", &self.receptor.bilhete])
            .arg(arquivo)
            .args(extras)
            .spawn()
            .unwrap()
    }

    fn enviar(&self, arquivo: &Path, extras: &[&str]) -> Output {
        self.iniciar_envio(arquivo, extras)
            .wait_with_output()
            .unwrap()
    }

    fn parcial(&self, nome: &str) -> PathBuf {
        self.destino.join(format!("{nome}.filehaul-parcial"))
    }

    fn esperar_parcial(&self, nome: &str, tamanho: usize) {
        let parcial = self.parcial(nome);
        esperar_ate(PRAZO, || {
            fs::metadata(&parcial).is_ok_and(|dados| dados.len() >= tamanho as u64)
        });
    }

    fn abrir_sessao(&self, tamanho: u64, bloco: u32, nome: &str) -> (CanalDoEmissor, u64) {
        abrir_sessao(
            &self.receptor.bilhete.parse().unwrap(),
            tamanho,
            bloco,
            nome,
        )
    }
}

fn ofertar(bilhete: &Bilhete, tamanho: u64, bloco: u32, nome: &str) -> CanalDoEmissor {
    let tcp = TcpStream::connect(("127.0.0.1", bilhete.porta)).unwrap();
    let mut canal = canal::conectar(tcp, bilhete.pino, PRAZO).unwrap();
    let token = bilhete.token;
    Quadro::Ola { token }.escrever(&mut canal).unwrap();
    Quadro::Oferta {
        tamanho,
        bloco,
        nome,
    }
    .escrever(&mut canal)
    .unwrap();
    canal
}

/// Cliente montado que fica na fase de blocos. Devolve também `blocos_tenho`.
fn abrir_sessao(bilhete: &Bilhete, tamanho: u64, bloco: u32, nome: &str) -> (CanalDoEmissor, u64) {
    let mut canal = ofertar(bilhete, tamanho, bloco, nome);
    let mut corpo = Vec::new();
    loop {
        match quadro::ler(&mut canal, Limite::SemBloco, &mut corpo).unwrap() {
            Quadro::Vivo => {}
            Quadro::Aceite { blocos_tenho, .. } => return (canal, blocos_tenho),
            outro => panic!("{nome}: {outro:?}"),
        }
    }
}

/// Manda os primeiros blocos do arquivo e devolve a raiz dele inteiro.
fn mandar_blocos(canal: &mut CanalDoEmissor, conteudo: &[u8], quantos: usize) -> Hash {
    let mut hashes = Vec::new();
    for (indice, dados) in conteudo.chunks(BLOCO).enumerate() {
        let hash = hash_do_bloco(dados);
        hashes.push(hash);
        if indice < quantos {
            Quadro::Bloco {
                indice: indice as u64,
                hash,
                dados,
            }
            .escrever(canal)
            .unwrap();
        }
    }
    raiz(Divisao::escolher(conteudo.len() as u64).unwrap(), &hashes)
}

fn campo(linha: &str, nome: &str) -> u64 {
    linha
        .split(' ')
        .find_map(|parte| parte.strip_prefix(nome)?.strip_prefix('='))
        .unwrap_or_else(|| panic!("sem {nome}: {linha:?}"))
        .parse()
        .unwrap()
}

/// O que muda quando alguém troca ou regrava o arquivo.
fn marca(arquivo: &Path) -> (u64, i64, i64, u64) {
    let dados = fs::metadata(arquivo).unwrap();
    (dados.ino(), dados.mtime(), dados.mtime_nsec(), dados.len())
}

#[test]
fn emissor_morto_retoma_ao_repetir_o_comando() {
    let mut cena = Cena::nova(&[]);
    let origem = cena.criar("video.bin", "video", 128 * MIB);
    let limite = ["--limite", "32M"];

    let mut emissor = cena.iniciar_envio(&origem, &limite);
    cena.esperar_parcial("video.bin", 128 * MIB * 3 / 10);
    matar(&mut emissor);
    assert_eq!(nomes(&cena.destino), ["video.bin.filehaul-parcial"]);

    let saida = cena.enviar(&origem, &limite);
    exigir_codigo(&saida, 0);
    assert!(iguais(&origem, &cena.destino.join("video.bin")));
    assert_eq!(nomes(&cena.destino), ["video.bin"]);
    let linha = texto(&saida.stdout);
    println!("{linha}");
    assert!(campo(&linha, "reaproveitados") >= 32 * MIB as u64);
    let do_receptor = cena.receptor.linha();
    assert_eq!(campo(&linha, "enviados"), campo(&do_receptor, "enviados"));
}

#[test]
fn receptor_morto_e_reiniciado_o_emissor_conclui_sozinho() {
    let mut cena = Cena::nova(&[]);
    let origem = cena.criar("video.bin", "video", 128 * MIB);

    let emissor = cena.iniciar_envio(&origem, &["--limite", "32M"]);
    cena.esperar_parcial("video.bin", 128 * MIB * 3 / 10);
    matar(&mut cena.receptor.processo);
    thread::sleep(Duration::from_secs(2));
    cena.receptor = Receptor::iniciar(&cena.casa, &cena.destino, PORTA, &[]);

    let saida = emissor.wait_with_output().unwrap();
    exigir_codigo(&saida, 0);
    assert!(iguais(&origem, &cena.destino.join("video.bin")));
    assert_eq!(nomes(&cena.destino), ["video.bin"]);
    let linha = texto(&saida.stdout);
    println!("{linha}{}", texto(&saida.stderr));
    assert!(campo(&linha, "reaproveitados") >= 32 * MIB as u64);
    assert!(texto(&saida.stderr).contains("tentando de novo"));
}

/// O parcial é plantado para a conta de bytes ser exata.
#[test]
fn so_o_bloco_que_nao_confere_e_reenviado() {
    let cena = Cena::nova(&[]);
    let origem = cena.criar("dados.bin", "dados", 30 * MIB + 5);
    let certo = fs::read(&origem).unwrap();

    let mut trocado = certo[..20 * MIB].to_vec();
    trocado[5 * MIB] ^= 1;
    let mut com_buraco = certo[..12 * MIB].to_vec();
    com_buraco[BLOCO..2 * BLOCO].fill(0);
    let sobra = [&certo[..], &[7; 7 * MIB]].concat();
    for (caso, parcial, reaproveitados) in [
        ("1 byte trocado", &trocado[..], 16 * MIB),
        ("cortado fora do bloco", &certo[..10 * MIB + 123], 8 * MIB),
        ("bloco zerado no meio", &com_buraco, 8 * MIB),
        ("inteiro", &certo, 30 * MIB + 5),
        ("maior, com o começo certo", &sobra, 30 * MIB + 5),
        ("maior, de outro conteúdo", &[9; 40 * MIB], 0),
        ("vazio", &[], 0),
    ] {
        fs::write(cena.parcial("dados.bin"), parcial).unwrap();
        let saida = cena.enviar(&origem, &[]);
        exigir_codigo(&saida, 0);
        let linha = texto(&saida.stdout);
        assert_eq!(
            campo(&linha, "reaproveitados"),
            reaproveitados as u64,
            "{caso}"
        );
        assert_eq!(nomes(&cena.destino), ["dados.bin"], "{caso}");
        assert!(iguais(&origem, &cena.destino.join("dados.bin")), "{caso}");
        fs::remove_file(cena.destino.join("dados.bin")).unwrap();
    }

    let vazia = cena.criar("vazia.bin", "", 0);
    fs::write(cena.parcial("vazia.bin"), &certo).unwrap();
    exigir_codigo(&cena.enviar(&vazia, &[]), 0);
    assert_eq!(nomes(&cena.destino), ["vazia.bin"]);
    assert!(iguais(&vazia, &cena.destino.join("vazia.bin")));
}

#[test]
fn origem_que_muda_sai_com_1_e_nao_cria_o_nome_final() {
    let cena = Cena::nova(&[]);
    let origem = cena.criar("dados.bin", "dados", 32 * MIB);
    fn abrir(caminho: &Path) -> File {
        OpenOptions::new().write(true).open(caminho).unwrap()
    }
    type Mudanca = (&'static str, fn(&Path));
    let mudancas: [Mudanca; 3] = [
        ("um byte regravado", |caminho| {
            abrir(caminho).write_all_at(b"x", 0).unwrap();
        }),
        ("cortada", |caminho| {
            abrir(caminho).set_len(MIB as u64).unwrap();
        }),
        ("trocada por outro arquivo", |caminho| {
            let outro = caminho.with_extension("novo");
            criar_arquivo(&outro, "outro", 32 * MIB);
            fs::rename(outro, caminho).unwrap();
        }),
    ];
    for (caso, mudar) in mudancas {
        criar_arquivo(&origem, "dados", 32 * MIB);
        let emissor = cena.iniciar_envio(&origem, &["--limite", "8M"]);
        cena.esperar_parcial("dados.bin", BLOCO);
        mudar(&origem);
        let saida = emissor.wait_with_output().unwrap();
        exigir_codigo(&saida, 1);
        let motivo = texto(&saida.stderr);
        assert!(motivo.contains("mudou durante o envio"), "{caso}: {motivo}");
        assert_eq!(
            nomes(&cena.destino),
            ["dados.bin.filehaul-parcial"],
            "{caso}"
        );
        fs::remove_file(cena.parcial("dados.bin")).unwrap();
    }
    exigir_codigo(&cena.enviar(&origem, &[]), 0);
    assert!(iguais(&origem, &cena.destino.join("dados.bin")));
}

#[test]
fn queda_depois_do_nome_final_repete_sem_regravar() {
    let mut cena = Cena::nova(&[]);
    let origem = cena.criar("dados.bin", "dados", 9 * MIB + 1);
    let conteudo = fs::read(&origem).unwrap();
    let final_ = cena.destino.join("dados.bin");

    let (mut canal, _) = cena.abrir_sessao(conteudo.len() as u64, BLOCO_PADRAO, "dados.bin");
    let raiz = mandar_blocos(&mut canal, &conteudo, usize::MAX);
    Quadro::Fim { raiz }.escrever(&mut canal).unwrap();
    drop(canal);
    assert!(cena.receptor.linha().contains("enviados=9437185 "));
    let antes = marca(&final_);

    let repetir = |cena: &mut Cena| {
        let saida = cena.enviar(&origem, &[]);
        exigir_codigo(&saida, 0);
        assert!(texto(&saida.stdout).contains(" enviados=0 reaproveitados=9437185 "));
        assert!(cena.receptor.linha().contains(" enviados=0 "));
        assert_eq!(nomes(&cena.destino), ["dados.bin"]);
        assert_eq!(marca(&final_), antes, "o arquivo entregue foi regravado");
    };
    repetir(&mut cena);

    // O estado de um receptor que morre entre criar o nome final e remover o parcial.
    fs::hard_link(&final_, cena.parcial("dados.bin")).unwrap();
    repetir(&mut cena);
    assert!(iguais(&origem, &final_));
}

#[test]
fn mesmo_tamanho_com_outro_conteudo_fica_intacto() {
    let cena = Cena::nova(&[]);
    let origem = cena.criar("dados.bin", "novo", 64 * MIB);
    let final_ = cena.destino.join("dados.bin");
    criar_arquivo(&final_, "do dono", 64 * MIB);
    let (antes, copia) = (marca(&final_), cena.origem.join("copia.bin"));
    fs::copy(&final_, &copia).unwrap();

    let inicio = Instant::now();
    let saida = cena.enviar(&origem, &["--limite", "4M"]);
    exigir_codigo(&saida, 3);
    assert!(
        inicio.elapsed() < Duration::from_secs(8),
        "mandou o arquivo inteiro antes de ver a recusa: {:?}",
        inicio.elapsed()
    );
    assert_eq!(nomes(&cena.destino), ["dados.bin"]);
    assert_eq!(marca(&final_), antes);
    assert!(iguais(&copia, &final_));
}

#[test]
fn mesmo_tamanho_com_outro_conteudo_e_trocado_com_sobrescrever() {
    let cena = Cena::nova(&["--sobrescrever"]);
    let origem = cena.criar("dados.bin", "novo", 9 * MIB + 1);
    let final_ = cena.destino.join("dados.bin");
    criar_arquivo(&final_, "do dono", 9 * MIB + 1);

    exigir_codigo(&cena.enviar(&origem, &[]), 0);
    assert_eq!(nomes(&cena.destino), ["dados.bin"]);
    assert!(iguais(&origem, &final_));

    let antes = marca(&final_);
    let saida = cena.enviar(&origem, &[]);
    exigir_codigo(&saida, 0);
    assert!(texto(&saida.stdout).contains(" enviados=0 "));
    assert_eq!(marca(&final_), antes);

    // Parcial de outro envio vale mais que o nome final.
    fs::write(cena.parcial("dados.bin"), b"sobra").unwrap();
    exigir_codigo(&cena.enviar(&origem, &[]), 0);
    assert_eq!(nomes(&cena.destino), ["dados.bin"]);
    assert!(iguais(&origem, &final_));
}

#[test]
fn espera_estourada_sai_com_2_na_rede_e_3_no_destino_ocupado() {
    let mut cena = Cena::nova(&[]);
    let origem = cena.criar("dados.bin", "dados", MIB);
    let presa = cena.abrir_sessao(MIB as u64, BLOCO_PADRAO, "dados.bin");
    let saida = cena.enviar(&origem, &["--espera", "2"]);
    exigir_codigo(&saida, 3);
    let motivo = texto(&saida.stderr);
    assert!(
        motivo.contains(
            "o destino ainda segura a sessão anterior deste arquivo; tentando de novo em 1 s"
        ),
        "{motivo}"
    );
    drop(presa);

    matar(&mut cena.receptor.processo);
    let inicio = Instant::now();
    let saida = cena.enviar(&origem, &["--espera", "2"]);
    exigir_codigo(&saida, 2);
    assert!(inicio.elapsed() >= Duration::from_secs(2));
    assert!(texto(&saida.stderr).contains("tentando de novo em 1 s"));
    exigir_codigo(&cena.enviar(&origem, &["--espera", "0"]), 2);
}

/// A raiz conferida é a do arquivo que estava lá; responder `CONCLUIDO` seria mentir sobre o que ficou.
#[test]
fn destino_mexido_durante_a_sessao_nao_conclui() {
    let cena = Cena::nova(&["--sobrescrever"]);
    let origem = cena.criar("dados.bin", "dados", MIB);
    let final_ = cena.destino.join("dados.bin");
    let parcial = cena.parcial("dados.bin");
    let outro = cena.criar("outro.bin", "outro", MIB);
    let aumentar = |caminho: &Path| {
        let arquivo = OpenOptions::new().write(true).open(caminho).unwrap();
        arquivo.set_len(MIB as u64 + 1).unwrap();
    };
    let concluir = |plantado: &Path, mexer: &dyn Fn(), esperado: u16, caso: &str| {
        fs::copy(&origem, plantado).unwrap();
        let (mut canal, blocos_tenho) = cena.abrir_sessao(MIB as u64, BLOCO_PADRAO, "dados.bin");
        assert_eq!(blocos_tenho, 1, "{caso}");
        mexer();
        let raiz = mandar_blocos(&mut canal, &fs::read(&origem).unwrap(), 0);
        Quadro::Fim { raiz }.escrever(&mut canal).unwrap();
        let mut corpo = Vec::new();
        loop {
            match quadro::ler(&mut canal, Limite::SemBloco, &mut corpo).unwrap() {
                Quadro::Vivo | Quadro::Tenho { .. } => {}
                Quadro::Erro { codigo, .. } => break assert_eq!(codigo, esperado, "{caso}"),
                outro => panic!("{caso}: {outro:?}"),
            }
        }
    };
    let trocar = || fs::rename(&outro, &final_).unwrap();
    concluir(&final_, &trocar, codigo::OCUPADO, "nome final trocado");
    let aumentar_final = || aumentar(&final_);
    concluir(
        &final_,
        &aumentar_final,
        codigo::INTERNO,
        "nome final maior",
    );
    fs::remove_file(&final_).unwrap();
    let aumentar_parcial = || aumentar(&parcial);
    concluir(
        &parcial,
        &aumentar_parcial,
        codigo::INTERNO,
        "parcial maior",
    );
    assert_eq!(nomes(&cena.destino), ["dados.bin.filehaul-parcial"]);
}

/// 1500 blocos não cabem num `TENHO` só.
#[test]
fn receptor_declara_o_parcial_em_varios_quadros() {
    let cena = Cena::nova(&[]);
    let bloco = BLOCO_MINIMO as usize;
    let parcial = cena.parcial("muitos.bin");
    criar_arquivo(&parcial, "muitos", 1500 * bloco);
    let esperados: Vec<Hash> = fs::read(&parcial)
        .unwrap()
        .chunks(bloco)
        .map(hash_do_bloco)
        .collect();

    let tamanho = 1501 * bloco as u64;
    let (mut canal, blocos_tenho) = cena.abrir_sessao(tamanho, BLOCO_MINIMO, "muitos.bin");
    assert_eq!(blocos_tenho, 1500);
    let mut recebidos: Vec<Hash> = Vec::new();
    let mut corpo = Vec::new();
    while recebidos.len() < 1500 {
        match quadro::ler(&mut canal, Limite::SemBloco, &mut corpo).unwrap() {
            Quadro::Vivo => {}
            Quadro::Tenho { primeiro, hashes } => {
                assert_eq!(primeiro, recebidos.len() as u64);
                recebidos.extend(hashes);
            }
            outro => panic!("{outro:?}"),
        }
    }
    assert!(recebidos == esperados);
}

/// Receptor montado no teste. O roteiro começa depois de `OLA` e `OFERTA`.
fn receptor_falso<T: Send + 'static>(
    roteiro: impl FnOnce(CanalDoReceptor) -> T + Send + 'static,
) -> (Bilhete, JoinHandle<T>) {
    let identidade = Identidade::nova().unwrap();
    let bilhete = Bilhete {
        host: "127.0.0.1".to_string(),
        porta: PORTA,
        pino: identidade.pino(),
        token: identidade.token,
    };
    let configuracao = canal::configurar_receptor(&identidade).unwrap();
    let ouvinte = TcpListener::bind(("127.0.0.1", PORTA)).unwrap();
    let tarefa = thread::spawn(move || {
        let (tcp, _) = ouvinte.accept().unwrap();
        let mut canal = canal::aceitar(tcp, configuracao, PRAZO).unwrap();
        let mut corpo = Vec::new();
        quadro::ler(&mut canal, Limite::SoOla, &mut corpo).unwrap();
        quadro::ler(&mut canal, Limite::SemBloco, &mut corpo).unwrap();
        roteiro(canal)
    });
    (bilhete, tarefa)
}

fn aceitar(canal: &mut CanalDoReceptor, blocos_tenho: u64) {
    Quadro::Aceite {
        sessao: [0; 16],
        blocos_tenho,
    }
    .escrever(canal)
    .unwrap();
}

/// Uma tentativa só: se a conexão cair, o envio falha.
fn opcoes_sem_reconexao() -> emissor::Opcoes {
    emissor::Opcoes {
        conexoes: 1,
        espera: Duration::ZERO,
        prazo: Duration::from_secs(1),
        intervalo_vivo: Duration::from_millis(200),
        avisar: guardar_aviso,
        ..emissor::Opcoes::default()
    }
}

#[test]
fn emissor_envia_so_o_que_o_destino_nao_declarou_igual() {
    let _porta = reservar_porta();
    let pasta = Pasta::nova();
    let origem = pasta.caminho().join("dados.bin");
    criar_arquivo(&origem, "dados", 5 * BLOCO);
    let hashes: Vec<Hash> = fs::read(&origem)
        .unwrap()
        .chunks(BLOCO)
        .map(hash_do_bloco)
        .collect();

    let (bilhete, servidor) = receptor_falso(move |mut canal| {
        Quadro::Vivo.escrever(&mut canal).unwrap();
        aceitar(&mut canal, 3);
        for quadro in [
            Quadro::Tenho {
                primeiro: 0,
                hashes: &hashes[..1],
            },
            Quadro::Vivo,
            Quadro::Tenho {
                primeiro: 2,
                hashes: &[[0; 32], hashes[3]],
            },
        ] {
            quadro.escrever(&mut canal).unwrap();
        }
        let mut corpo = Vec::new();
        let mut indices = Vec::new();
        loop {
            match quadro::ler(&mut canal, Limite::ComBloco(BLOCO_PADRAO), &mut corpo).unwrap() {
                Quadro::Vivo => {}
                Quadro::Bloco { indice, .. } => indices.push(indice),
                Quadro::Fim { raiz } => {
                    Quadro::Concluido { raiz }.escrever(&mut canal).unwrap();
                    return indices;
                }
                outro => panic!("{outro:?}"),
            }
        }
    });
    let resumo = emissor::enviar(&bilhete, &origem, &opcoes_sem_reconexao()).unwrap();
    assert_eq!(servidor.join().unwrap(), [1, 2, 4]);
    assert_eq!(resumo.enviados, 3 * BLOCO as u64);
}

#[test]
fn emissor_recusa_declaracao_que_nao_fecha() {
    let _porta = reservar_porta();
    let pasta = Pasta::nova();
    let origem = pasta.caminho().join("dados.bin");
    criar_arquivo(&origem, "dados", 2 * BLOCO + 1);
    let um: &[Hash] = &[[0; 32]];
    let dois: &[Hash] = &[[0; 32]; 2];
    for (caso, blocos_tenho, declarados) in [
        ("mais blocos que o arquivo", 4, vec![]),
        ("índice fora da faixa", 2, vec![(2, dois)]),
        ("índice que estoura 64 bits", 2, vec![(u64::MAX, dois)]),
        ("fora de ordem", 2, vec![(1, um), (0, um)]),
        ("repetido", 2, vec![(1, um), (1, um)]),
        ("mais hashes que o anunciado", 1, vec![(0, dois)]),
    ] {
        let (bilhete, servidor) = receptor_falso(move |mut canal| {
            aceitar(&mut canal, blocos_tenho);
            for (primeiro, hashes) in declarados {
                // O emissor pode já ter desistido no quadro anterior.
                let _ = Quadro::Tenho { primeiro, hashes }.escrever(&mut canal);
            }
            quadro::ler(&mut canal, Limite::SemBloco, &mut Vec::new()).is_err()
        });
        let erro = emissor::enviar(&bilhete, &origem, &opcoes_sem_reconexao()).unwrap_err();
        assert!(servidor.join().unwrap(), "{caso}: mandou quadro");
        match erro {
            emissor::Erro::Recusado(recusa) => {
                assert_eq!(recusa.codigo, codigo::QUADRO_INVALIDO, "{caso}");
            }
            outro => panic!("{caso}: {outro}"),
        }
    }
}

/// Na segunda volta a origem muda depois de o último bloco ter sido lido, durante a pausa do limite.
#[test]
fn origem_que_muda_avisa_o_destino_com_erro_11() {
    let _porta = reservar_porta();
    let pasta = Pasta::nova();
    let origem = pasta.caminho().join("dados.bin");
    for muda_no_fim in [false, true] {
        criar_arquivo(&origem, "dados", 2 * BLOCO);
        let alvo = origem.clone();
        let (bilhete, servidor) = receptor_falso(move |mut canal| {
            let mudar = || fs::write(&alvo, b"outro").unwrap();
            if !muda_no_fim {
                mudar();
            }
            aceitar(&mut canal, 0);
            let mut corpo = Vec::new();
            loop {
                match quadro::ler(&mut canal, Limite::ComBloco(BLOCO_PADRAO), &mut corpo).unwrap() {
                    Quadro::Bloco { indice: 1, .. } => mudar(),
                    Quadro::Erro { codigo, .. } => return codigo,
                    Quadro::Fim { .. } => panic!("concluiu com a origem trocada"),
                    _ => {}
                }
            }
        });
        let opcoes = emissor::Opcoes {
            limite: Some(BLOCO as u64),
            ..opcoes_sem_reconexao()
        };
        let erro = emissor::enviar(&bilhete, &origem, &opcoes).unwrap_err();
        assert!(matches!(erro, emissor::Erro::OrigemMudou(_)), "{erro}");
        assert_eq!(servidor.join().unwrap(), codigo::ORIGEM_MUDOU);
    }
}

/// Com a escrita presa, o emissor só sai pelo prazo. Se o destino mandou `ERRO` nesse meio tempo, é ele que vale.
#[test]
fn destino_que_para_de_ler_estoura_o_prazo_de_escrita() {
    let _porta = reservar_porta();
    let pasta = Pasta::nova();
    let origem = pasta.caminho().join("dados.bin");
    criar_arquivo(&origem, "dados", 32 * MIB);
    for manda_erro in [false, true] {
        let (soltar, esperar) = mpsc::channel::<()>();
        let (bilhete, servidor) = receptor_falso(move |mut canal| {
            aceitar(&mut canal, 0);
            if manda_erro {
                thread::sleep(Duration::from_millis(500));
                Quadro::Erro {
                    codigo: codigo::SEM_ESPACO,
                    mensagem: "sem espaço",
                }
                .escrever(&mut canal)
                .unwrap();
            }
            let _ = esperar.recv_timeout(PRAZO);
        });
        let inicio = Instant::now();
        let erro = emissor::enviar(&bilhete, &origem, &opcoes_sem_reconexao()).unwrap_err();
        let demora = inicio.elapsed();
        drop(soltar);
        servidor.join().unwrap();
        // No Linux, a escrita que estoura o prazo depois de entregar uma parte volta como sucesso, e a seguinte
        // espera de novo: são perto de 3 s. O defeito que este teste vigia levava 4,1 s já no macOS.
        assert!(
            demora < Duration::from_secs(4),
            "prazo de 1 s, saiu em {demora:?}"
        );
        match erro {
            emissor::Erro::Rede(_) => assert!(!manda_erro, "perdeu o ERRO do destino"),
            emissor::Erro::Recusado(recusa) => assert_eq!(recusa.codigo, codigo::SEM_ESPACO),
            outro => panic!("{outro}"),
        }
    }
}

/// Um teste só, porque o receptor da biblioteca segura a porta até o processo acabar.
///
/// Cada bloco relido, e a conclusão, demora mais que o prazo de leitura do outro lado: sem `VIVO` a conexão cai.
#[test]
fn com_prazo_de_1_segundo_o_sinal_de_vida_segura_a_conexao() {
    let pasta = Pasta::nova();
    let destino = pasta.subpasta("destino");
    let opcoes = receptor::Opcoes {
        escutar: SocketAddr::from(([127, 0, 0, 1], PORTA_DA_BIBLIOTECA)),
        prazo: Duration::from_secs(1),
        intervalo_vivo: Duration::from_millis(200),
        atraso_teste: Duration::from_millis(1200),
        ..receptor::Opcoes::novas(destino.clone())
    };
    let receptor = receptor::Receptor::iniciar(opcoes, &Identidade::nova().unwrap()).unwrap();
    let bilhete = receptor.bilhete().clone();
    thread::spawn(move || -> () { receptor.atender() });

    let origem = pasta.caminho().join("dados.bin");
    criar_arquivo(&origem, "dados", 3 * BLOCO + 1);
    releitura_demorada(&bilhete, &origem, &destino);
    emissor_que_so_pula_blocos(&bilhete, &origem);
    pausa_do_limite_maior_que_o_prazo(&bilhete, &origem);
    cliente_calado_solta_a_sessao(&bilhete, &origem, &destino);
    receptor_larga_a_releitura_de_quem_foi_embora(&bilhete, &destino);
}

fn exigir_enviados(resumo: Result<Resumo, emissor::Erro>, esperado: usize) {
    let resumo = resumo.unwrap_or_else(|erro| panic!("{erro}"));
    assert_eq!(resumo.enviados, esperado as u64);
}

fn releitura_demorada(bilhete: &Bilhete, origem: &Path, destino: &Path) {
    let conteudo = fs::read(origem).unwrap();
    fs::write(
        destino.join("dados.bin.filehaul-parcial"),
        &conteudo[..2 * BLOCO],
    )
    .unwrap();
    let inicio = Instant::now();
    exigir_enviados(
        emissor::enviar(bilhete, origem, &opcoes_sem_reconexao()),
        BLOCO + 1,
    );
    assert!(inicio.elapsed() > Duration::from_secs(2));
    assert!(iguais(origem, &destino.join("dados.bin")));
}

/// O destino já tem tudo, e o emissor lê a origem mais devagar que o prazo de leitura do receptor.
fn emissor_que_so_pula_blocos(bilhete: &Bilhete, origem: &Path) {
    let opcoes = emissor::Opcoes {
        atraso_teste: Duration::from_millis(400),
        ..opcoes_sem_reconexao()
    };
    exigir_enviados(emissor::enviar(bilhete, origem, &opcoes), 0);
}

/// A 2 MiB por segundo, cada bloco cheio pede 2 s de pausa.
fn pausa_do_limite_maior_que_o_prazo(bilhete: &Bilhete, origem: &Path) {
    let opcoes = emissor::Opcoes {
        nome: Some("devagar.bin".to_string()),
        limite: Some(2 * MIB as u64),
        ..opcoes_sem_reconexao()
    };
    let inicio = Instant::now();
    exigir_enviados(emissor::enviar(bilhete, origem, &opcoes), 3 * BLOCO + 1);
    assert!(inicio.elapsed() >= Duration::from_secs(6));
}

fn cliente_calado_solta_a_sessao(bilhete: &Bilhete, origem: &Path, destino: &Path) {
    let calado = "calado.bin";
    let conteudo = fs::read(origem).unwrap();
    let tamanho = conteudo.len() as u64;
    let (mut canal, _) = abrir_sessao(bilhete, tamanho, BLOCO_PADRAO, calado);
    mandar_blocos(&mut canal, &conteudo, 1);

    let opcoes = emissor::Opcoes {
        nome: Some(calado.to_string()),
        espera: PRAZO,
        ..opcoes_sem_reconexao()
    };
    exigir_enviados(
        emissor::enviar(bilhete, origem, &opcoes),
        conteudo.len() - BLOCO,
    );
    assert!(iguais(origem, &destino.join(calado)));
    let avisos = AVISOS.lock().unwrap();
    assert!(
        avisos
            .iter()
            .any(|aviso| aviso.contains("segura a sessão anterior")),
        "o destino não estava ocupado: {avisos:?}"
    );
    drop(canal);
}

/// Reler os 160 blocos levaria 48 s com quatro leitores.
fn receptor_larga_a_releitura_de_quem_foi_embora(bilhete: &Bilhete, destino: &Path) {
    let tamanho = 160 * BLOCO_MINIMO as usize;
    criar_arquivo(
        &destino.join("abandonado.bin.filehaul-parcial"),
        "abandonado",
        tamanho,
    );
    let ofertar = || {
        let mut canal = ofertar(bilhete, tamanho as u64, BLOCO_MINIMO, "abandonado.bin");
        let mut corpo = Vec::new();
        match quadro::ler(&mut canal, Limite::SemBloco, &mut corpo).unwrap() {
            Quadro::Vivo => true,
            Quadro::Erro {
                codigo: codigo::OCUPADO,
                ..
            } => {
                thread::sleep(Duration::from_millis(200));
                false
            }
            outro => panic!("{outro:?}"),
        }
    };
    assert!(ofertar(), "a primeira oferta não começou a releitura");
    esperar_ate(Duration::from_secs(10), ofertar);
}
