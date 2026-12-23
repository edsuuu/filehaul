use crate::bilhete::{Bilhete, Token, separar_endereco};
use crate::canal::{self, CanalDoReceptor, Identidade};
use crate::destino::{Destino, conferir_hard_link};
use crate::integridade::{Divisao, Hash};
use crate::quadro::{
    self, Falha, HASHES_POR_TENHO, IdSessao, Limite, Quadro, Recusa, codigo, conferir_oferta,
};
use crate::sessao::{self, Sessao, VIGIA};
use crate::{Resumo, nome};
use rustls::ServerConfig;
use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::panic;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};
use subtle::ConstantTimeEq;

const PRAZO_DO_OLA: Duration = Duration::from_secs(10);
const CONEXOES_MAXIMO: usize = 64;
/// O tipo do erro que representa o `ERRO` recebido do emissor.
const DESISTENCIA: io::ErrorKind = io::ErrorKind::ConnectionAborted;

#[derive(Debug, Clone)]
pub struct Opcoes {
    pub pasta: PathBuf,
    pub escutar: SocketAddr,
    /// `HOST[:PORTA]` que vai no bilhete no lugar do endereço de escuta.
    pub anunciar: Option<String>,
    /// Troca o arquivo de mesmo nome que já existir. Dispensa hard link na pasta.
    pub sobrescrever: bool,
    /// Bytes que uma oferta pode declarar, abaixo do limite do protocolo.
    pub max_tamanho: Option<u64>,
    /// Tempo máximo de uma leitura ou escrita parada.
    pub prazo: Duration,
    pub intervalo_vivo: Duration,
    /// Espera artificial por bloco relido do disco e antes de concluir. Só os testes usam.
    pub atraso_teste: Duration,
}

impl Opcoes {
    pub fn novas(pasta: PathBuf) -> Self {
        Self {
            pasta,
            escutar: SocketAddr::from((Ipv4Addr::UNSPECIFIED, 4210)),
            anunciar: None,
            sobrescrever: false,
            max_tamanho: None,
            prazo: Duration::from_secs(60),
            intervalo_vivo: Duration::from_secs(10),
            atraso_teste: Duration::ZERO,
        }
    }
}

/// As sessões abertas, para a conexão extra achar a dela.
#[derive(Default)]
struct Sessoes(Mutex<HashMap<IdSessao, Arc<Sessao>>>);

impl Sessoes {
    fn travar(&self) -> MutexGuard<'_, HashMap<IdSessao, Arc<Sessao>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn abrir(&self, sessao: Sessao) -> io::Result<Aberta<'_>> {
        let (id, sessao) = (canal::aleatorio()?, Arc::new(sessao));
        self.travar().insert(id, Arc::clone(&sessao));
        Ok(Aberta {
            sessoes: self,
            id,
            sessao,
        })
    }
}

/// A sessão enquanto a conexão principal existe. Ao ser largada, encerra as extras.
struct Aberta<'a> {
    sessoes: &'a Sessoes,
    id: IdSessao,
    sessao: Arc<Sessao>,
}

impl Drop for Aberta<'_> {
    fn drop(&mut self) {
        self.sessoes.travar().remove(&self.id);
        self.sessao.encerrar(None);
    }
}

pub struct Receptor {
    ouvinte: TcpListener,
    configuracao: Arc<ServerConfig>,
    bilhete: Bilhete,
    opcoes: Arc<Opcoes>,
    sessoes: Arc<Sessoes>,
}

impl Receptor {
    /// Confere as opções e começa a escutar.
    ///
    /// # Errors
    /// Pasta inválida ou sem hard link, porta ocupada ou endereço de anúncio inválido.
    pub fn iniciar(opcoes: Opcoes, identidade: &Identidade) -> io::Result<Self> {
        if !opcoes.pasta.is_dir() {
            let mensagem = format!("{} não é uma pasta", opcoes.pasta.display());
            return Err(io::Error::new(io::ErrorKind::NotADirectory, mensagem));
        }
        if !opcoes.sobrescrever {
            conferir_hard_link(&opcoes.pasta)?;
        }
        let configuracao = canal::configurar_receptor(identidade)?;
        let ouvinte = TcpListener::bind(opcoes.escutar).map_err(|erro| {
            io::Error::new(
                erro.kind(),
                format!("não deu para escutar em {}: {erro}", opcoes.escutar),
            )
        })?;
        let (host, porta) = endereco_do_bilhete(opcoes.anunciar.as_deref(), ouvinte.local_addr()?)?;
        let bilhete = Bilhete {
            host,
            porta,
            pino: identidade.pino(),
            token: identidade.token,
        };
        Ok(Self {
            ouvinte,
            configuracao,
            bilhete,
            opcoes: Arc::new(opcoes),
            sessoes: Arc::default(),
        })
    }

    pub fn bilhete(&self) -> &Bilhete {
        &self.bilhete
    }

    /// Atende uma conexão por thread, até o processo morrer. A que passa do teto é fechada sem resposta.
    pub fn atender(&self) -> ! {
        let vagas = Arc::new(());
        loop {
            let atendida = self.ouvinte.accept().and_then(|(tcp, origem)| {
                let vaga = Arc::clone(&vagas);
                if Arc::strong_count(&vagas) > CONEXOES_MAXIMO + 1 {
                    return Ok(());
                }
                let configuracao = Arc::clone(&self.configuracao);
                let opcoes = Arc::clone(&self.opcoes);
                let sessoes = Arc::clone(&self.sessoes);
                let token = self.bilhete.token;
                thread::Builder::new().spawn(move || {
                    let _vaga = vaga;
                    if let Err(falha) = atender_conexao(tcp, configuracao, token, &opcoes, &sessoes)
                    {
                        let motivo = explicar(&falha);
                        avisar(&format!("conexão de {origem} encerrada: {motivo}"));
                    }
                })?;
                Ok(())
            });
            if let Err(erro) = atendida {
                avisar(&format!("conexão não atendida: {erro}"));
                thread::sleep(Duration::from_millis(100));
            }
        }
    }
}

/// Queda é o caso comum (Ctrl-C ou rede no emissor), e o texto do TLS para ela não diz o que fazer.
fn explicar(falha: &Falha) -> String {
    let queda = match falha {
        Falha::Rede(erro) => match erro.kind() {
            io::ErrorKind::UnexpectedEof | io::ErrorKind::ConnectionReset => {
                "fechou antes de terminar"
            }
            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut => "parou de responder",
            _ => return falha.to_string(),
        },
        Falha::Recusa(_) => return falha.to_string(),
    };
    format!("o emissor {queda}; repetir o comando lá continua de onde parou")
}

fn avisar(mensagem: &str) {
    let _ = writeln!(io::stderr(), "{}", nome::limpar(mensagem));
}

fn endereco_do_bilhete(anunciar: Option<&str>, escuta: SocketAddr) -> io::Result<(String, u16)> {
    if let Some(texto) = anunciar {
        let (host, porta) = separar_endereco(texto).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "--anunciar espera HOST ou HOST:PORTA, com IPv6 entre colchetes",
            )
        })?;
        return Ok((host, porta.unwrap_or(escuta.port())));
    }
    let ip = if escuta.ip().is_unspecified() {
        ip_da_rota_padrao()?
    } else {
        escuta.ip()
    };
    Ok((ip.to_string(), escuta.port()))
}

/// `connect` em UDP não manda pacote: só faz o sistema escolher a interface de saída.
fn ip_da_rota_padrao() -> io::Result<IpAddr> {
    let consultar = || {
        let soquete = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
        soquete.connect((Ipv4Addr::new(192, 0, 2, 1), 9))?;
        soquete.local_addr()
    };
    consultar()
        .map(|endereco| endereco.ip())
        .map_err(|erro: io::Error| {
            io::Error::new(
                erro.kind(),
                format!("não achei o IP desta máquina ({erro}); informe com --anunciar"),
            )
        })
}

/// Se o aviso da recusa não chegar, o outro lado vê a conexão cair; a falha devolvida continua sendo a recusa.
fn atender_conexao(
    tcp: TcpStream,
    configuracao: Arc<ServerConfig>,
    token: Token,
    opcoes: &Opcoes,
    sessoes: &Sessoes,
) -> Result<(), Falha> {
    let prazo = PRAZO_DO_OLA.min(opcoes.prazo);
    let ola_chegou = vigiar_ola(&tcp, prazo)?;
    let mut canal = canal::aceitar(tcp, configuracao, prazo)?;
    let resultado = conversar(&mut canal, token, opcoes, sessoes, ola_chegou);
    if let Err(Falha::Recusa(recusa)) = &resultado {
        let _ = canal::entregar_erro(&mut canal, recusa);
    }
    resultado
}

/// Derruba a conexão que não completar handshake e `OLA` no prazo, até o `Sender` ser largado.
///
/// O prazo do socket vale por leitura: quem mandasse um byte por vez seguraria a vaga sem fim.
fn vigiar_ola(tcp: &TcpStream, prazo: Duration) -> io::Result<Sender<()>> {
    let tcp = tcp.try_clone()?;
    let (ola_chegou, esperar) = mpsc::channel();
    thread::Builder::new().spawn(move || {
        if esperar.recv_timeout(prazo) == Err(RecvTimeoutError::Timeout) {
            let _ = tcp.shutdown(Shutdown::Both);
        }
    })?;
    Ok(ola_chegou)
}

fn conversar(
    canal: &mut CanalDoReceptor,
    token: Token,
    opcoes: &Opcoes,
    sessoes: &Sessoes,
    ola_chegou: Sender<()>,
) -> Result<(), Falha> {
    let mut corpo = Vec::new();
    let ola = quadro::ler(canal, Limite::SoOla, &mut corpo);
    drop(ola_chegou);
    let conferido = match ola? {
        Quadro::Ola { token: recebido } => bool::from(recebido.ct_eq(&token)),
        _ => false,
    };
    if !conferido {
        return Err(Recusa::nova(codigo::NAO_AUTORIZADO, "bilhete não autorizado").into());
    }
    canal.sock.set_read_timeout(Some(opcoes.prazo))?;
    canal.sock.set_write_timeout(Some(opcoes.prazo))?;

    match ler_autorizado(canal, Limite::SemBloco, &mut corpo)? {
        Quadro::Oferta {
            tamanho,
            bloco,
            nome,
        } => {
            let divisao = conferir_oferta(tamanho, bloco, nome)?;
            let nome = nome.to_string();
            atender_principal(canal, divisao, nome, opcoes, sessoes, &mut corpo)
        }
        Quadro::Entrar { sessao } => atender_extra(canal, sessao, opcoes, sessoes, &mut corpo),
        _ => Err(Recusa::nova(codigo::QUADRO_INVALIDO, "esperava OFERTA ou ENTRAR").into()),
    }
}

fn atender_principal(
    canal: &mut CanalDoReceptor,
    divisao: Divisao,
    nome: String,
    opcoes: &Opcoes,
    sessoes: &Sessoes,
    corpo: &mut Vec<u8>,
) -> Result<(), Falha> {
    if opcoes
        .max_tamanho
        .is_some_and(|maximo| divisao.tamanho() > maximo)
    {
        let mensagem = "o arquivo passa do tamanho que este destino aceita";
        return Err(Recusa::nova(codigo::GRANDE_DEMAIS, mensagem).into());
    }
    let inicio = Instant::now();
    let (retomada, rede) = com_vivo(canal, opcoes.intervalo_vivo, |desistir| {
        let tamanho = divisao.tamanho();
        let destino = Destino::abrir(&opcoes.pasta, &nome, tamanho, opcoes.sobrescrever)?;
        Sessao::retomar(divisao, destino, opcoes.atraso_teste, desistir)
    });
    rede?;
    let aberta = sessoes.abrir(retomada?)?;
    let sessao = &*aberta.sessao;
    let blocos_tenho = sessao.blocos_tenho();
    let aceite = Quadro::Aceite {
        sessao: aberta.id,
        blocos_tenho,
    };
    canal::escrever(canal, &aceite)?;
    for primeiro in (0..blocos_tenho).step_by(HASHES_POR_TENHO) {
        let hashes = &sessao.declarados(primeiro, blocos_tenho);
        canal::escrever(canal, &Quadro::Tenho { primeiro, hashes })?;
    }

    // O que uma extra recusou vale mais que o jeito como a principal percebeu o fim da sessão.
    let trocar_falha = |falha| sessao.tirar_falha().unwrap_or(falha);
    let raiz = receber_blocos(canal, divisao, sessao, opcoes.prazo, corpo).map_err(trocar_falha)?;
    let (concluida, rede) = com_vivo(canal, opcoes.intervalo_vivo, |desistir| {
        thread::sleep(opcoes.atraso_teste);
        sessao.concluir(raiz, desistir)
    });
    concluida.map_err(trocar_falha)?;
    let resumo = Resumo {
        nome,
        bytes: divisao.tamanho(),
        enviados: sessao.enviados(),
        duracao: inicio.elapsed(),
        raiz,
    };
    let _ = writeln!(io::stdout(), "{resumo}");
    rede?;
    canal::escrever(canal, &Quadro::Concluido { raiz })?;
    // Com a resposta na mão, o emissor pode já ter fechado.
    let _ = canal::fechar_escrita(canal);
    Ok(())
}

/// Extra que fecha ou cai não encerra a sessão: se levou blocos, a conclusão dá por falta deles. Já o `ERRO`, mandado
/// ou recebido, encerra.
fn atender_extra(
    canal: &mut CanalDoReceptor,
    id: IdSessao,
    opcoes: &Opcoes,
    sessoes: &Sessoes,
    corpo: &mut Vec<u8>,
) -> Result<(), Falha> {
    let entrada = sessoes.travar().get(&id).and_then(Sessao::entrar);
    let Some(extra) = entrada else {
        return Err(Recusa::nova(codigo::OCUPADO, "essa sessão não existe mais").into());
    };
    let sessao = extra.sessao();
    let aceite = Quadro::Aceite {
        sessao: id,
        blocos_tenho: 0,
    };
    canal::escrever(canal, &aceite)?;
    let divisao = sessao.divisao();
    let falha = match receber_blocos(canal, divisao, sessao, opcoes.prazo, corpo) {
        Ok(_) => Recusa::nova(codigo::QUADRO_INVALIDO, "FIM só vale na principal").into(),
        Err(Falha::Rede(erro))
            if erro.kind() == io::ErrorKind::UnexpectedEof || sessao.encerrada() =>
        {
            return Ok(());
        }
        Err(falha) => falha,
    };
    match &falha {
        Falha::Recusa(recusa) => sessao.encerrar(Some(recusa.clone().into())),
        Falha::Rede(erro) if erro.kind() == DESISTENCIA => {
            sessao.encerrar(Some(io::Error::new(DESISTENCIA, erro.to_string()).into()));
        }
        Falha::Rede(_) => {}
    }
    Err(falha)
}

/// Grava os blocos de uma conexão até o `FIM`, e devolve a raiz dele.
fn receber_blocos(
    canal: &mut CanalDoReceptor,
    divisao: Divisao,
    sessao: &Sessao,
    prazo: Duration,
    corpo: &mut Vec<u8>,
) -> Result<Hash, Falha> {
    // No macOS, mudar o prazo falha se o outro lado já fechou. O que ele mandou antes ainda precisa ser lido.
    let _ = canal.sock.set_read_timeout(Some(VIGIA.min(prazo)));
    let mut leitor = LeitorDaSessao {
        canal,
        sessao,
        prazo,
    };
    let resultado = loop {
        match ler_autorizado(&mut leitor, Limite::ComBloco(divisao.bloco()), corpo) {
            Ok(Quadro::Vivo) => {}
            Ok(Quadro::Bloco {
                indice,
                hash,
                dados,
            }) => {
                if let Err(falha) = sessao.receber_bloco(indice, hash, dados) {
                    break Err(falha);
                }
            }
            Ok(Quadro::Fim { raiz }) => break Ok(raiz),
            Ok(_) => {
                break Err(Recusa::nova(codigo::QUADRO_INVALIDO, "esperava BLOCO ou FIM").into());
            }
            Err(falha) => break Err(falha),
        }
    };
    let _ = canal.sock.set_read_timeout(Some(prazo));
    resultado
}

/// Leitura que também acaba quando outra conexão encerra a sessão. O prazo do socket é só o intervalo da conferência.
///
/// ponytail: `prazo` vale por registro do TLS (até 16 KiB), e não por byte. Rede abaixo de 280 bytes por segundo cai;
/// contar por byte pede embrulhar o socket.
struct LeitorDaSessao<'a> {
    canal: &'a mut CanalDoReceptor,
    sessao: &'a Sessao,
    prazo: Duration,
}

impl Read for LeitorDaSessao<'_> {
    fn read(&mut self, dados: &mut [u8]) -> io::Result<usize> {
        let inicio = Instant::now();
        loop {
            match self.canal.read(dados) {
                Err(erro) if erro.kind() == io::ErrorKind::WouldBlock => {
                    if self.sessao.encerrada() {
                        return Err(sessao::acabou());
                    }
                    if inicio.elapsed() >= self.prazo {
                        return Err(erro);
                    }
                }
                lido => return lido,
            }
        }
    }
}

/// Faz o trabalho em outra thread e manda `VIVO` a cada intervalo, até ele acabar.
///
/// Se o `VIVO` não sai, liga o sinal de desistir que o trabalho recebe e devolve a falha de rede junto do resultado.
fn com_vivo<T: Send>(
    canal: &mut CanalDoReceptor,
    intervalo: Duration,
    trabalho: impl FnOnce(&AtomicBool) -> T + Send,
) -> (T, io::Result<()>) {
    let desistir = &AtomicBool::new(false);
    thread::scope(|escopo| {
        let (trabalhando, acabou) = mpsc::channel::<()>();
        let tarefa = escopo.spawn(move || {
            let _trabalhando = trabalhando;
            trabalho(desistir)
        });
        let mut rede = Ok(());
        while rede.is_ok() && acabou.recv_timeout(intervalo) == Err(RecvTimeoutError::Timeout) {
            rede = canal::escrever(canal, &Quadro::Vivo);
            desistir.store(rede.is_err(), Ordering::Relaxed);
        }
        let resultado = tarefa
            .join()
            .unwrap_or_else(|panico| panic::resume_unwind(panico));
        (resultado, rede)
    })
}

/// `ERRO` recebido encerra a conexão como queda, porque não pode ser respondido com `ERRO`.
fn ler_autorizado<'a>(
    canal: &mut impl Read,
    limite: Limite,
    corpo: &'a mut Vec<u8>,
) -> Result<Quadro<'a>, Falha> {
    match quadro::ler(canal, limite, corpo)? {
        Quadro::Erro { mensagem, .. } => {
            Err(io::Error::new(DESISTENCIA, format!("o emissor desistiu: {mensagem}")).into())
        }
        quadro => Ok(quadro),
    }
}
