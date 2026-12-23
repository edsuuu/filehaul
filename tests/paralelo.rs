mod apoio;

use apoio::{
    MIB, Pasta, Receptor, criar_arquivo, esperar_ate, exigir_codigo, filehaul, iguais, matar,
    nomes, texto,
};
use filehaul::bilhete::Bilhete;
use filehaul::canal::{self, CanalDoEmissor, CanalDoReceptor, Identidade};
use filehaul::integridade::{BLOCO_MINIMO, BLOCO_PADRAO, Divisao, Hash, hash_do_bloco, raiz};
use filehaul::quadro::{self, Falha, IdSessao, Limite, Quadro, codigo};
use filehaul::{emissor, receptor};
use std::collections::BTreeSet;
use std::fs;
use std::io::{ErrorKind, Read};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Output};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

const PORTA: u16 = 4564;
/// O receptor da biblioteca segura a porta até o processo acabar.
const PORTA_DA_BIBLIOTECA: u16 = 4563;
const PRAZO: Duration = Duration::from_secs(30);
const BLOCO: usize = BLOCO_PADRAO as usize;
const PEQUENO: usize = BLOCO_MINIMO as usize;
const NOME: &str = "dados.bin";

static UM_POR_VEZ: Mutex<()> = Mutex::new(());

fn reservar_porta() -> MutexGuard<'static, ()> {
    UM_POR_VEZ.lock().unwrap_or_else(PoisonError::into_inner)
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
    fn nova() -> Self {
        let porta = reservar_porta();
        let pasta = Pasta::nova();
        let (casa, destino) = (pasta.subpasta("casa"), pasta.subpasta("destino"));
        Self {
            receptor: Receptor::iniciar(&casa, &destino, PORTA, &[]),
            origem: pasta.caminho().join(NOME),
            destino,
            casa,
            _pasta: pasta,
            _porta: porta,
        }
    }

    fn iniciar_envio(&self, extras: &[&str]) -> Child {
        filehaul(&self.casa)
            .args(["enviar", &self.receptor.bilhete])
            .arg(&self.origem)
            .args(extras)
            .spawn()
            .unwrap()
    }

    fn enviar(&self, extras: &[&str]) -> Output {
        self.iniciar_envio(extras).wait_with_output().unwrap()
    }

    fn parcial(&self) -> PathBuf {
        self.destino.join(format!("{NOME}.filehaul-parcial"))
    }

    fn esperar_parcial(&self, tamanho: usize) {
        esperar_ate(PRAZO, || {
            fs::metadata(self.parcial()).is_ok_and(|dados| dados.len() >= tamanho as u64)
        });
    }

    fn exigir_entregue(&self) {
        assert_eq!(nomes(&self.destino), [NOME]);
        assert!(iguais(&self.origem, &self.destino.join(NOME)));
    }

    /// Envia, confere e apaga o que chegou. Devolve os segundos da linha `concluido`.
    fn medir(&self, conexoes: &str) -> f64 {
        let saida = self.enviar(&["--conexoes", conexoes]);
        exigir_codigo(&saida, 0);
        self.exigir_entregue();
        fs::remove_file(self.destino.join(NOME)).unwrap();
        campo(&texto(&saida.stdout), "segundos").parse().unwrap()
    }
}

fn campo(linha: &str, nome: &str) -> String {
    linha
        .split(' ')
        .find_map(|parte| parte.strip_prefix(nome)?.strip_prefix('='))
        .unwrap_or_else(|| panic!("sem {nome}: {linha:?}"))
        .to_string()
}

#[test]
fn chega_igual_com_4_e_com_16_conexoes() {
    let cena = Cena::nova();
    criar_arquivo(&cena.origem, "paralelo", 256 * MIB);
    for conexoes in ["4", "16"] {
        println!("{conexoes} conexões: {} s", cena.medir(conexoes));
    }
}

#[test]
fn conexoes_fora_de_1_a_16_sao_recusadas() {
    let cena = Cena::nova();
    criar_arquivo(&cena.origem, "paralelo", 1);
    for conexoes in ["0", "17"] {
        let saida = cena.enviar(&["--conexoes", conexoes]);
        exigir_codigo(&saida, 1);
        assert!(texto(&saida.stderr).contains("de 1 a 16"));
    }
    assert!(nomes(&cena.destino).is_empty());
}

#[test]
fn queda_no_meio_do_envio_paralelo_retoma() {
    let mut cena = Cena::nova();
    criar_arquivo(&cena.origem, "paralelo", 128 * MIB);
    let opcoes = ["--conexoes", "4", "--limite", "32M"];

    let mut emissor = cena.iniciar_envio(&opcoes);
    cena.esperar_parcial(128 * MIB * 3 / 10);
    matar(&mut emissor);
    let emissor = cena.iniciar_envio(&opcoes);
    cena.esperar_parcial(128 * MIB * 6 / 10);
    matar(&mut cena.receptor.processo);
    assert_eq!(nomes(&cena.destino), [format!("{NOME}.filehaul-parcial")]);

    // Os buracos que quatro conexões deixam, sem depender de onde a queda caiu.
    let mut parcial = fs::read(cena.parcial()).unwrap();
    parcial[3 * BLOCO..4 * BLOCO].fill(0);
    parcial[5 * BLOCO..6 * BLOCO].fill(0);
    fs::write(cena.parcial(), parcial).unwrap();
    cena.receptor = Receptor::iniciar(&cena.casa, &cena.destino, PORTA, &[]);

    let saida = emissor.wait_with_output().unwrap();
    exigir_codigo(&saida, 0);
    cena.exigir_entregue();
    let linha = texto(&saida.stdout);
    println!("{linha}{}", texto(&saida.stderr));
    let reaproveitados: usize = campo(&linha, "reaproveitados").parse().unwrap();
    assert!((48 * MIB..=120 * MIB).contains(&reaproveitados), "{linha}");
}

/// O `ERRO` 3 nasce em qualquer conexão e fecha as outras. O emissor não pode confundir isso com queda.
#[test]
fn recusa_com_4_conexoes_sai_com_3() {
    let cena = Cena::nova();
    criar_arquivo(&cena.origem, "novo", 64 * MIB);
    let final_ = cena.destino.join(NOME);
    let copia = cena.casa.join("copia.bin");
    criar_arquivo(&copia, "do dono", 64 * MIB);
    fs::copy(&copia, &final_).unwrap();
    for _ in 0..5 {
        let saida = cena.enviar(&["--conexoes", "4"]);
        exigir_codigo(&saida, 3);
        let motivo = texto(&saida.stderr);
        assert!(motivo.contains("código 3"), "{motivo}");
        assert!(!motivo.contains("tentando de novo"), "{motivo}");
    }
    assert_eq!(nomes(&cena.destino), [NOME]);
    assert!(iguais(&copia, &final_));
}

#[test]
fn origem_que_muda_com_4_conexoes_sai_com_1() {
    let cena = Cena::nova();
    criar_arquivo(&cena.origem, "dados", 64 * MIB);
    let emissor = cena.iniciar_envio(&["--conexoes", "4", "--limite", "8M"]);
    cena.esperar_parcial(BLOCO);
    criar_arquivo(&cena.origem, "outro", 64 * MIB);
    let saida = emissor.wait_with_output().unwrap();
    exigir_codigo(&saida, 1);
    assert!(texto(&saida.stderr).contains("mudou durante o envio"));
    assert_eq!(nomes(&cena.destino), [format!("{NOME}.filehaul-parcial")]);
}

/// Uma sessão de blocos pequenos aberta por um cliente montado.
struct Montada {
    bilhete: Bilhete,
    principal: CanalDoEmissor,
    id: IdSessao,
    blocos: Vec<Vec<u8>>,
}

impl Montada {
    fn abrir(cena: &Cena, quantos: u8) -> Self {
        let bilhete: Bilhete = cena.receptor.bilhete.parse().unwrap();
        let inicio = Instant::now();
        loop {
            let mut principal = autorizar(&bilhete);
            Quadro::Oferta {
                tamanho: u64::from(quantos) * PEQUENO as u64,
                bloco: BLOCO_MINIMO,
                nome: NOME,
            }
            .escrever(&mut principal)
            .unwrap();
            match quadro::ler(&mut principal, Limite::SemBloco, &mut Vec::new()).unwrap() {
                Quadro::Aceite {
                    sessao,
                    blocos_tenho,
                } => {
                    if blocos_tenho > 0 {
                        quadro::ler(&mut principal, Limite::SemBloco, &mut Vec::new()).unwrap();
                    }
                    let blocos = (0..quantos).map(|byte| vec![byte + 1; PEQUENO]).collect();
                    return Self {
                        bilhete,
                        principal,
                        id: sessao,
                        blocos,
                    };
                }
                // A sessão anterior ainda está saindo.
                Quadro::Erro {
                    codigo: codigo::OCUPADO,
                    ..
                } if inicio.elapsed() < Duration::from_secs(3) => {}
                outro => panic!("{outro:?}"),
            }
            thread::sleep(Duration::from_millis(50));
        }
    }

    fn pedir_entrada(&self) -> CanalDoEmissor {
        let mut extra = autorizar(&self.bilhete);
        let sessao = self.id;
        Quadro::Entrar { sessao }.escrever(&mut extra).unwrap();
        extra
    }

    fn entrar(&self) -> CanalDoEmissor {
        let mut extra = self.pedir_entrada();
        let aceite = Quadro::Aceite {
            sessao: self.id,
            blocos_tenho: 0,
        };
        let mut corpo = Vec::new();
        assert_eq!(
            quadro::ler(&mut extra, Limite::SemBloco, &mut corpo).unwrap(),
            aceite
        );
        extra
    }

    fn bloco(&self, indice: usize) -> Quadro<'_> {
        let dados = &self.blocos[indice];
        Quadro::Bloco {
            indice: indice as u64,
            hash: hash_do_bloco(dados),
            dados,
        }
    }

    fn mandar_fim(&mut self) -> Hash {
        let tamanho = (self.blocos.len() * PEQUENO) as u64;
        let hashes: Vec<Hash> = self
            .blocos
            .iter()
            .map(|dados| hash_do_bloco(dados))
            .collect();
        let raiz = raiz(Divisao::nova(tamanho, BLOCO_MINIMO).unwrap(), &hashes);
        Quadro::Fim { raiz }.escrever(&mut self.principal).unwrap();
        raiz
    }
}

fn autorizar(bilhete: &Bilhete) -> CanalDoEmissor {
    let tcp = TcpStream::connect(("127.0.0.1", bilhete.porta)).unwrap();
    let mut canal = canal::conectar(tcp, bilhete.pino, PRAZO).unwrap();
    let token = bilhete.token;
    Quadro::Ola { token }.escrever(&mut canal).unwrap();
    canal
}

fn exigir_erro(canal: &mut CanalDoEmissor, esperado: u16, caso: &str) {
    match quadro::ler(canal, Limite::SemBloco, &mut Vec::new()) {
        Ok(Quadro::Erro { codigo, .. }) => assert_eq!(codigo, esperado, "{caso}"),
        outro => panic!("{caso}: {outro:?}"),
    }
}

fn exigir_fechada(canal: &mut CanalDoEmissor, caso: &str) {
    let inicio = Instant::now();
    let lido = quadro::ler(canal, Limite::SemBloco, &mut Vec::new()).map(|quadro| {
        panic!("{caso}: {quadro:?}");
    });
    let Err(Falha::Rede(erro)) = lido else {
        panic!("{caso}: {lido:?}")
    };
    let parou = matches!(erro.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut);
    assert!(
        !parou && inicio.elapsed() < Duration::from_secs(3),
        "{caso}: {erro}"
    );
}

#[test]
fn receptor_espera_os_blocos_das_extras_antes_de_concluir() {
    let cena = Cena::nova();
    let mut montada = Montada::abrir(&cena, 3);
    let (mut primeira, mut segunda) = (montada.entrar(), montada.entrar());
    montada.bloco(2).escrever(&mut primeira).unwrap();
    let bloco = montada.blocos[0].clone();
    Quadro::Bloco {
        indice: 0,
        hash: hash_do_bloco(&bloco),
        dados: &bloco,
    }
    .escrever(&mut montada.principal)
    .unwrap();
    // Extra que cai sem dever bloco não atrapalha.
    drop(primeira);
    let raiz = montada.mandar_fim();
    thread::sleep(Duration::from_millis(500));
    assert_eq!(nomes(&cena.destino), [format!("{NOME}.filehaul-parcial")]);

    montada.bloco(1).escrever(&mut segunda).unwrap();
    drop(segunda);
    let mut corpo = Vec::new();
    assert_eq!(
        quadro::ler(&mut montada.principal, Limite::SemBloco, &mut corpo).unwrap(),
        Quadro::Concluido { raiz }
    );
    assert_eq!(nomes(&cena.destino), [NOME]);
    assert!(fs::read(cena.destino.join(NOME)).unwrap() == montada.blocos.concat());

    exigir_erro(
        &mut montada.pedir_entrada(),
        codigo::OCUPADO,
        "entrada tardia",
    );
}

#[test]
fn erro_numa_conexao_encerra_a_sessao_inteira() {
    let cena = Cena::nova();
    let mandar = |extra: &mut CanalDoEmissor, quadro: Quadro<'_>| quadro.escrever(extra).unwrap();
    type Defeito = fn(&Montada) -> Quadro<'_>;
    let defeitos: [(&str, u16, Defeito); 4] = [
        ("hash errado", codigo::BLOCO_INVALIDO, |montada| {
            Quadro::Bloco {
                indice: 1,
                hash: [0; 32],
                dados: &montada.blocos[1],
            }
        }),
        ("índice repetido", codigo::BLOCO_INVALIDO, |montada| {
            montada.bloco(0)
        }),
        ("FIM na extra", codigo::QUADRO_INVALIDO, |_| Quadro::Fim {
            raiz: [0; 32],
        }),
        ("OFERTA na extra", codigo::QUADRO_INVALIDO, |_| {
            Quadro::Oferta {
                tamanho: 1,
                bloco: BLOCO_MINIMO,
                nome: "outro.bin",
            }
        }),
    ];
    for (caso, esperado, defeito) in defeitos {
        let mut montada = Montada::abrir(&cena, 3);
        let (mut ruim, mut calada) = (montada.entrar(), montada.entrar());
        mandar(&mut ruim, montada.bloco(0));
        mandar(&mut ruim, defeito(&montada));
        exigir_erro(&mut ruim, esperado, caso);
        exigir_erro(&mut montada.principal, esperado, caso);
        exigir_fechada(&mut calada, caso);
        fs::remove_file(cena.parcial()).unwrap();
    }

    // Com o `FIM` já mandado, o defeito da extra ainda precisa chegar à principal.
    let mut montada = Montada::abrir(&cena, 3);
    let mut ruim = montada.entrar();
    montada.mandar_fim();
    mandar(&mut ruim, Quadro::Fim { raiz: [0; 32] });
    exigir_erro(
        &mut montada.principal,
        codigo::QUADRO_INVALIDO,
        "depois do FIM",
    );
    drop(ruim);

    // `ERRO` do emissor numa extra encerra tudo sem resposta.
    let mut montada = Montada::abrir(&cena, 3);
    let mut extra = montada.entrar();
    mandar(
        &mut extra,
        Quadro::Erro {
            codigo: codigo::ORIGEM_MUDOU,
            mensagem: "desisti",
        },
    );
    exigir_fechada(&mut montada.principal, "ERRO do emissor");
    exigir_fechada(&mut extra, "ERRO do emissor, na extra");

    // Principal que cai leva as extras e solta o arquivo.
    let montada = Montada::abrir(&cena, 3);
    let mut extra = montada.entrar();
    drop(montada.principal);
    exigir_fechada(&mut extra, "principal caiu");
    Montada::abrir(&cena, 3);
}

/// O bloco estragado do parcial já tem hash: a sessão parece completa antes de o bloco certo chegar pela extra.
#[test]
fn receptor_espera_o_bloco_que_troca_o_do_parcial() {
    let cena = Cena::nova();
    for chega in [true, false] {
        fs::write(cena.parcial(), vec![0; 2 * PEQUENO]).unwrap();
        let mut montada = Montada::abrir(&cena, 2);
        let mut extra = montada.entrar();
        montada.bloco(0).escrever(&mut extra).unwrap();
        let raiz = montada.mandar_fim();
        thread::sleep(Duration::from_millis(300));
        if chega {
            montada.bloco(1).escrever(&mut extra).unwrap();
        }
        drop(extra);
        if !chega {
            exigir_erro(&mut montada.principal, codigo::OCUPADO, "troca perdida");
            continue;
        }
        let mut corpo = Vec::new();
        assert_eq!(
            quadro::ler(&mut montada.principal, Limite::SemBloco, &mut corpo).unwrap(),
            Quadro::Concluido { raiz }
        );
        assert!(fs::read(cena.destino.join(NOME)).unwrap() == montada.blocos.concat());
        fs::remove_file(cena.destino.join(NOME)).unwrap();
    }
}

/// Bloco que se perdeu com a extra é recuperável: `ERRO` 4, e não 10.
#[test]
fn bloco_perdido_com_a_extra_pede_nova_tentativa() {
    let cena = Cena::nova();
    let mut montada = Montada::abrir(&cena, 1);
    let extra = montada.entrar();
    montada.mandar_fim();
    drop(extra);
    exigir_erro(&mut montada.principal, codigo::OCUPADO, "bloco perdido");
}

/// Uma tentativa só: se uma conexão cair, o envio falha.
fn opcoes_sem_reconexao() -> emissor::Opcoes {
    emissor::Opcoes {
        conexoes: 4,
        espera: Duration::ZERO,
        prazo: Duration::from_secs(1),
        intervalo_vivo: Duration::from_millis(200),
        ..emissor::Opcoes::default()
    }
}

/// A 4 MiB por segundo na soma, cada uma das quatro conexões manda um bloco a cada 4 s.
#[test]
fn limite_baixo_com_prazo_de_1_segundo_conclui_sem_reconectar() {
    let pasta = Pasta::nova();
    let destino = pasta.subpasta("destino");
    let opcoes = receptor::Opcoes {
        escutar: SocketAddr::from(([127, 0, 0, 1], PORTA_DA_BIBLIOTECA)),
        prazo: Duration::from_secs(1),
        intervalo_vivo: Duration::from_millis(200),
        ..receptor::Opcoes::novas(destino.clone())
    };
    let receptor = receptor::Receptor::iniciar(opcoes, &Identidade::nova().unwrap()).unwrap();
    let bilhete = receptor.bilhete().clone();
    thread::spawn(move || -> () { receptor.atender() });
    let origem = pasta.caminho().join(NOME);
    criar_arquivo(&origem, "devagar", 10 * BLOCO);

    let opcoes = emissor::Opcoes {
        limite: Some(BLOCO as u64),
        ..opcoes_sem_reconexao()
    };
    let inicio = Instant::now();
    let resumo = emissor::enviar(&bilhete, &origem, &opcoes).unwrap();
    let demora = inicio.elapsed();
    println!("10 blocos a 1 bloco por segundo: {demora:?}");
    assert_eq!(resumo.enviados, 10 * BLOCO as u64);
    assert!(
        demora >= Duration::from_secs(10),
        "passou do limite: {demora:?}"
    );
    assert!(
        demora < Duration::from_secs(18),
        "abaixo do limite: {demora:?}"
    );
    assert!(iguais(&origem, &destino.join(NOME)));
}

/// Receptor montado no teste. O roteiro começa com todas na fase de blocos.
fn receptor_falso(
    ouvinte: &TcpListener,
    identidade: &Identidade,
    conexoes: usize,
) -> Vec<CanalDoReceptor> {
    let configuracao = canal::configurar_receptor(identidade).unwrap();
    let mut canais: Vec<CanalDoReceptor> = Vec::new();
    for numero in 0..conexoes {
        let (tcp, _) = ouvinte.accept().unwrap();
        let mut canal = canal::aceitar(tcp, Arc::clone(&configuracao), PRAZO).unwrap();
        let mut corpo = Vec::new();
        quadro::ler(&mut canal, Limite::SoOla, &mut corpo).unwrap();
        match quadro::ler(&mut canal, Limite::SemBloco, &mut corpo).unwrap() {
            Quadro::Oferta { .. } if numero == 0 => {}
            Quadro::Entrar { sessao } if numero > 0 => assert_eq!(sessao, [9; 16]),
            outro => panic!("conexão {numero}: {outro:?}"),
        }
        Quadro::Aceite {
            sessao: [9; 16],
            blocos_tenho: 0,
        }
        .escrever(&mut canal)
        .unwrap();
        canais.push(canal);
    }
    canais
}

fn iniciar_falso() -> (TcpListener, Identidade, Bilhete) {
    let identidade = Identidade::nova().unwrap();
    let bilhete = Bilhete {
        host: "127.0.0.1".to_string(),
        porta: PORTA,
        pino: identidade.pino(),
        token: identidade.token,
    };
    let ouvinte = TcpListener::bind(("127.0.0.1", PORTA)).unwrap();
    (ouvinte, identidade, bilhete)
}

/// As extras só começam a ler depois que a principal, sem mais blocos, manda o primeiro `VIVO`.
#[test]
fn emissor_reparte_os_blocos_e_so_manda_fim_depois_das_extras() {
    let _porta = reservar_porta();
    let pasta = Pasta::nova();
    let origem = pasta.caminho().join(NOME);
    criar_arquivo(&origem, "dados", 24 * BLOCO + 1);
    let (ouvinte, identidade, bilhete) = iniciar_falso();
    let servidor = thread::spawn(move || {
        let canais = receptor_falso(&ouvinte, &identidade, 4);
        let (contar, contados) = mpsc::channel();
        let sinal = Arc::new(AtomicBool::new(false));
        let tarefas: Vec<_> = canais
            .into_iter()
            .enumerate()
            .map(|(numero, mut canal)| {
                let (contar, sinal) = (contar.clone(), Arc::clone(&sinal));
                thread::spawn(move || {
                    if numero > 0 {
                        esperar_ate(PRAZO, || sinal.load(Ordering::Relaxed));
                    }
                    let mut corpo = Vec::new();
                    loop {
                        match quadro::ler(&mut canal, Limite::ComBloco(BLOCO_PADRAO), &mut corpo) {
                            Ok(Quadro::Bloco { indice, .. }) => {
                                contar.send((numero, indice)).unwrap();
                            }
                            Ok(Quadro::Vivo) => sinal.store(true, Ordering::Relaxed),
                            Ok(Quadro::Fim { raiz }) if numero == 0 => {
                                return Some((canal, raiz));
                            }
                            Err(Falha::Rede(_)) if numero > 0 => return None,
                            outro => panic!("conexão {numero}: {outro:?}"),
                        }
                    }
                })
            })
            .collect();
        drop(contar);
        let mut tarefas = tarefas.into_iter();
        let (mut principal, raiz) = tarefas.next().unwrap().join().unwrap().unwrap();
        let extras: Vec<_> = tarefas.collect();
        thread::sleep(Duration::from_millis(100));
        assert!(extras.iter().all(|extra| extra.is_finished()), "FIM cedo");
        Quadro::Concluido { raiz }.escrever(&mut principal).unwrap();
        contados.iter().collect::<Vec<(usize, u64)>>()
    });
    let opcoes = emissor::Opcoes {
        prazo: PRAZO,
        ..opcoes_sem_reconexao()
    };
    emissor::enviar(&bilhete, &origem, &opcoes).unwrap();
    let blocos = servidor.join().unwrap();
    let mut indices: Vec<u64> = blocos.iter().map(|(_, indice)| *indice).collect();
    indices.sort_unstable();
    assert_eq!(indices, (0..25).collect::<Vec<u64>>());
    let conexoes: BTreeSet<usize> = blocos.iter().map(|(numero, _)| *numero).collect();
    assert_eq!(conexoes.len(), 4, "conexão sem bloco: {blocos:?}");
}

/// Destino no teto de conexões: ele fecha as extras sem resposta.
#[test]
fn sem_vaga_para_as_extras_a_principal_manda_tudo() {
    let _porta = reservar_porta();
    let pasta = Pasta::nova();
    let origem = pasta.caminho().join(NOME);
    criar_arquivo(&origem, "dados", 6 * BLOCO);
    let (ouvinte, identidade, bilhete) = iniciar_falso();
    let servidor = thread::spawn(move || {
        let mut principal = receptor_falso(&ouvinte, &identidade, 1).remove(0);
        for _ in 0..3 {
            drop(ouvinte.accept().unwrap());
        }
        let (mut corpo, mut blocos) = (Vec::new(), 0);
        loop {
            match quadro::ler(&mut principal, Limite::ComBloco(BLOCO_PADRAO), &mut corpo).unwrap() {
                Quadro::Bloco { .. } => blocos += 1,
                Quadro::Fim { raiz } => {
                    Quadro::Concluido { raiz }.escrever(&mut principal).unwrap();
                    return blocos;
                }
                _ => {}
            }
        }
    });
    emissor::enviar(&bilhete, &origem, &opcoes_sem_reconexao()).unwrap();
    assert_eq!(servidor.join().unwrap(), 6);
}

/// A especificação só obriga o `ERRO` na principal. Extra que fecha antes dele não é queda de rede.
#[test]
fn erro_na_principal_vale_mais_que_extra_fechada() {
    let _porta = reservar_porta();
    let pasta = Pasta::nova();
    let origem = pasta.caminho().join(NOME);
    criar_arquivo(&origem, "dados", 24 * BLOCO);
    let (ouvinte, identidade, bilhete) = iniciar_falso();
    let servidor = thread::spawn(move || {
        let mut canais = receptor_falso(&ouvinte, &identidade, 4);
        canais.truncate(1);
        thread::sleep(Duration::from_millis(300));
        let mut principal = canais.remove(0);
        Quadro::Erro {
            codigo: codigo::SEM_ESPACO,
            mensagem: "sem espaço",
        }
        .escrever(&mut principal)
        .unwrap();
        let _ = principal.read_to_end(&mut Vec::new());
    });
    let erro = emissor::enviar(&bilhete, &origem, &opcoes_sem_reconexao()).unwrap_err();
    servidor.join().unwrap();
    match erro {
        emissor::Erro::Recusado(recusa) => assert_eq!(recusa.codigo, codigo::SEM_ESPACO),
        outro => panic!("{outro}"),
    }
}

/// Mede o produto inteiro, com o `sync_all` do receptor no tempo. Rodadas alternadas, e vale a melhor de cada lado: a
/// carga dos outros processos só soma tempo.
#[test]
#[ignore = "depende da carga da máquina"]
fn quatro_conexoes_passam_de_1_3_vez_a_vazao_de_uma() {
    let cena = Cena::nova();
    criar_arquivo(&cena.origem, "vazao", 1024 * MIB);
    let (mut uma, mut quatro) = (Vec::new(), Vec::new());
    for _ in 0..10 {
        uma.push(cena.medir("1"));
        quatro.push(cena.medir("4"));
    }
    println!("1 conexão: {uma:?} s\n4 conexões: {quatro:?} s");
    let medianas = mediana(&mut uma) / mediana(&mut quatro);
    // `mediana` deixou os tempos em ordem.
    let melhores = uma[0] / quatro[0];
    println!("4 conexões contra 1: {melhores:.2} vezes na melhor rodada, {medianas:.2} na mediana");
    assert!(melhores >= 1.3, "{melhores:.2}");
}

fn mediana(tempos: &mut [f64]) -> f64 {
    tempos.sort_by(f64::total_cmp);
    tempos[tempos.len() / 2]
}

/// Só mede: o tempo entre a `OFERTA` e o `ACEITE` com 1 GiB já no destino, com o arquivo ainda no cache do sistema.
#[test]
#[ignore = "medição"]
fn custo_de_reler_o_parcial() {
    let cena = Cena::nova();
    criar_arquivo(&cena.parcial(), "releitura", 1024 * MIB);
    let bilhete: Bilhete = cena.receptor.bilhete.parse().unwrap();
    let mut tempos = Vec::new();
    for _ in 0..5 {
        let mut canal = autorizar(&bilhete);
        let inicio = Instant::now();
        Quadro::Oferta {
            tamanho: 1024 * MIB as u64,
            bloco: BLOCO_PADRAO,
            nome: NOME,
        }
        .escrever(&mut canal)
        .unwrap();
        match quadro::ler(&mut canal, Limite::SemBloco, &mut Vec::new()).unwrap() {
            Quadro::Aceite { blocos_tenho, .. } => assert_eq!(blocos_tenho, 256),
            outro => panic!("{outro:?}"),
        }
        tempos.push(inicio.elapsed().as_secs_f64());
        drop(canal);
        thread::sleep(Duration::from_secs(1));
    }
    println!(
        "releitura: {tempos:?} s, mediana {:.2} GiB/s",
        1.0 / mediana(&mut tempos)
    );
}
