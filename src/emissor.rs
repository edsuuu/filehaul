use crate::bilhete::Bilhete;
use crate::canal::{self, CanalDoEmissor};
use crate::integridade::{Divisao, Hash, hash_do_bloco, raiz};
use crate::quadro::{self, Falha, IdSessao, Limite, Quadro, Recusa, codigo};
use crate::{Resumo, nome};
use std::fmt;
use std::fs::{self, File, Metadata};
use std::io;
use std::net::{TcpStream, ToSocketAddrs};
use std::os::unix::fs::{FileExt, MetadataExt};
use std::panic;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

const PAUSA_MINIMA: Duration = Duration::from_secs(1);
const PAUSA_MAXIMA: Duration = Duration::from_secs(30);
const CONEXOES_MAXIMO: usize = 16;
/// Quanto uma conexão pausada demora, no máximo, para ver que outra falhou.
const PASSO: Duration = Duration::from_millis(100);

#[derive(Debug, Clone)]
pub struct Opcoes {
    /// De 1 a 16. Arquivo com menos blocos que isso usa uma por bloco.
    pub conexoes: usize,
    /// Bytes por segundo, na soma das conexões.
    pub limite: Option<u64>,
    /// Nome no destino, no lugar do nome do arquivo de origem.
    pub nome: Option<String>,
    /// Tempo sem progresso antes de desistir. Zero é uma tentativa só.
    pub espera: Duration,
    /// Tempo máximo de uma leitura ou escrita parada.
    pub prazo: Duration,
    pub intervalo_vivo: Duration,
    /// Espera artificial por bloco lido do disco. Só os testes usam.
    pub atraso_teste: Duration,
    /// Bytes já resolvidos, para quem chama mostrar o andamento.
    pub progresso: Arc<AtomicU64>,
    /// A parte de `progresso` que foi pela rede, sem os blocos que o destino já tinha.
    pub enviados: Arc<AtomicU64>,
    /// Recebe o motivo de cada nova tentativa.
    pub avisar: fn(&str),
}

impl Default for Opcoes {
    fn default() -> Self {
        Self {
            conexoes: 4,
            limite: None,
            nome: None,
            espera: Duration::from_secs(300),
            prazo: Duration::from_secs(60),
            intervalo_vivo: Duration::from_secs(10),
            atraso_teste: Duration::ZERO,
            progresso: Arc::default(),
            enviados: Arc::default(),
            avisar: |mensagem| eprintln!("{mensagem}"),
        }
    }
}

#[derive(Debug)]
pub enum Erro {
    /// Uso errado, arquivo de origem ou destino que não é o do bilhete. Repetir não resolve.
    Local(String),
    /// O arquivo de origem mudou entre o começo e o fim do envio.
    OrigemMudou(String),
    /// A rede caiu. Repetir pode resolver.
    Rede(io::Error),
    /// O outro lado recusou.
    Recusado(Recusa),
}

impl fmt::Display for Erro {
    fn fmt(&self, saida: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Local(mensagem) | Self::OrigemMudou(mensagem) => saida.write_str(mensagem),
            Self::Rede(erro) => {
                write!(
                    saida,
                    "{}; repita o comando para continuar",
                    descrever_queda(erro)
                )
            }
            Self::Recusado(recusa) => {
                write!(
                    saida,
                    "o destino recusou: {} (código {})",
                    nome::limpar(&recusa.mensagem),
                    recusa.codigo
                )
            }
        }
    }
}

impl std::error::Error for Erro {}

impl Erro {
    /// O motivo de uma falha que pode passar sozinha; `None` quando repetir não resolve.
    fn temporario(&self) -> Option<String> {
        match self {
            Self::Rede(erro) => Some(descrever_queda(erro)),
            Self::Recusado(recusa) if recusa.codigo == codigo::OCUPADO => {
                Some(nome::limpar(&recusa.mensagem))
            }
            _ => None,
        }
    }
}

fn descrever_queda(erro: &io::Error) -> String {
    match erro.kind() {
        io::ErrorKind::ConnectionRefused => {
            "ninguém está recebendo no endereço do bilhete".to_string()
        }
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut => {
            "o destino parou de responder".to_string()
        }
        io::ErrorKind::UnexpectedEof => "o destino fechou a conexão".to_string(),
        _ => format!("a conexão caiu ({erro})"),
    }
}

impl From<Falha> for Erro {
    fn from(falha: Falha) -> Self {
        match falha {
            Falha::Rede(erro) => Self::from(erro),
            Falha::Recusa(recusa) => Self::Recusado(recusa),
        }
    }
}

impl From<io::Error> for Erro {
    fn from(erro: io::Error) -> Self {
        if canal::destino_e_outro(&erro) {
            return Self::Local(
                "quem respondeu nesse endereço não é o dono do bilhete; nada foi enviado. \
                 Copie o bilhete atual do destino"
                    .to_string(),
            );
        }
        Self::Rede(erro)
    }
}

/// Envia um arquivo e espera o destino confirmar que ele está inteiro e sincronizado.
///
/// Queda de rede e destino ocupado são tentados de novo até `espera` passar sem progresso. O resumo é o da sessão que
/// concluiu, e a duração é a do envio todo.
///
/// # Errors
/// Ver [`Erro`].
pub fn enviar(bilhete: &Bilhete, origem: &Path, opcoes: &Opcoes) -> Result<Resumo, Erro> {
    if !(1..=CONEXOES_MAXIMO).contains(&opcoes.conexoes) {
        return Err(Erro::Local(format!(
            "--conexoes vai de 1 a {CONEXOES_MAXIMO}"
        )));
    }
    if opcoes.limite == Some(0) {
        return Err(Erro::Local(
            "--limite precisa ser maior que zero".to_string(),
        ));
    }
    let nome = nome_no_destino(origem, opcoes.nome.as_deref())?;
    let origem = Origem::abrir(origem)?;
    let divisao = origem.divisao;
    let envio = Envio {
        bilhete,
        opcoes,
        nome: &nome,
        origem,
        hashes: vec![OnceLock::new(); divisao.blocos() as usize],
        progrediu: AtomicBool::new(false),
    };

    let inicio = Instant::now();
    let mut parado_desde = inicio;
    let mut pausa = PAUSA_MINIMA;
    let (enviados, raiz) = loop {
        let erro = match envio.tentar() {
            Ok(concluido) => break concluido,
            Err(erro) => erro,
        };
        let Some(motivo) = erro.temporario() else {
            return Err(erro);
        };
        if envio.progrediu.swap(false, Ordering::Relaxed) {
            parado_desde = Instant::now();
            pausa = PAUSA_MINIMA;
        }
        pausa = pausa.min(opcoes.espera.saturating_sub(parado_desde.elapsed()));
        if pausa.is_zero() {
            return Err(erro);
        }
        let segundos = pausa.as_secs_f64().ceil();
        (opcoes.avisar)(&format!("{motivo}; tentando de novo em {segundos} s"));
        thread::sleep(pausa);
        pausa = PAUSA_MAXIMA.min(pausa * 2);
    };
    Ok(Resumo {
        bytes: divisao.tamanho(),
        enviados,
        duracao: inicio.elapsed(),
        raiz,
        nome,
    })
}

/// O que atravessa as tentativas de um mesmo envio.
struct Envio<'a> {
    bilhete: &'a Bilhete,
    opcoes: &'a Opcoes,
    nome: &'a str,
    origem: Origem<'a>,
    /// Hashes da origem já calculados. Bloco que o destino declara igual não é lido de novo.
    hashes: Vec<OnceLock<Hash>>,
    /// O destino deu sinal de vida ou recebeu bloco nesta tentativa.
    progrediu: AtomicBool,
}

/// O que as conexões de uma sessão dividem na fase de blocos.
struct Fila {
    declarados: Vec<Option<Hash>>,
    proximo: AtomicU64,
    enviados: AtomicU64,
    /// Quando o limite deixa sair o próximo bloco.
    livre: Mutex<Instant>,
    /// Uma conexão falhou, e as outras largam o que falta.
    parar: AtomicBool,
}

impl Fila {
    fn vigiar(&self, resultado: Result<(), Erro>) -> Result<(), Erro> {
        self.parar.fetch_or(resultado.is_err(), Ordering::Relaxed);
        resultado
    }
}

impl Envio<'_> {
    /// Uma sessão inteira. Devolve os bytes enviados nela e a raiz.
    fn tentar(&self) -> Result<(u64, Hash), Erro> {
        self.origem.conferir()?;
        let mut conexao = self.conectar()?;
        let resultado = self.transferir(&mut conexao);
        if matches!(resultado, Err(Erro::OrigemMudou(_))) {
            let recusa = Recusa::nova(codigo::ORIGEM_MUDOU, "a origem mudou durante o envio");
            let _ = canal::entregar_erro(&mut conexao.canal, &recusa);
        }
        resultado
    }

    fn conectar(&self) -> Result<Conexao, Erro> {
        let mut conexao = Conexao {
            canal: conectar(self.bilhete, self.opcoes.prazo)?,
            intervalo_vivo: self.opcoes.intervalo_vivo,
            ultimo_envio: Instant::now(),
        };
        let token = self.bilhete.token;
        conexao.escrever(&Quadro::Ola { token })?;
        Ok(conexao)
    }

    fn transferir(&self, conexao: &mut Conexao) -> Result<(u64, Hash), Erro> {
        let divisao = self.origem.divisao;
        conexao.escrever(&Quadro::Oferta {
            tamanho: divisao.tamanho(),
            bloco: divisao.bloco(),
            nome: self.nome,
        })?;
        let (sessao, declarados) = self.receber_declarados(conexao)?;
        self.opcoes.progresso.store(0, Ordering::Relaxed);
        self.opcoes.enviados.store(0, Ordering::Relaxed);
        let fila = Fila {
            declarados,
            proximo: AtomicU64::new(0),
            enviados: AtomicU64::new(0),
            livre: Mutex::new(Instant::now()),
            parar: AtomicBool::new(false),
        };
        self.repartir_blocos(conexao, sessao, &fila)?;

        self.origem.conferir()?;
        let raiz = raiz(divisao, self.hashes.iter().filter_map(OnceLock::get));
        conexao.escrever(&Quadro::Fim { raiz })?;
        let mut corpo = Vec::new();
        loop {
            match conexao.ler(&mut corpo)? {
                Quadro::Vivo => self.progrediu.store(true, Ordering::Relaxed),
                Quadro::Concluido { raiz: recebida } if recebida == raiz => {
                    return Ok((fila.enviados.into_inner(), raiz));
                }
                Quadro::Concluido { .. } => {
                    return Err(Erro::Recusado(Recusa::nova(
                        codigo::RAIZ_DIFERENTE,
                        "o destino confirmou outra raiz",
                    )));
                }
                _ => return Err(fora_de_hora()),
            }
        }
    }

    /// Resolve todos os blocos, pela principal e pelas extras, e só volta com as extras fechadas.
    fn repartir_blocos(
        &self,
        conexao: &mut Conexao,
        sessao: IdSessao,
        fila: &Fila,
    ) -> Result<(), Erro> {
        let conexoes = (self.opcoes.conexoes as u64).min(self.origem.divisao.blocos());
        let (principal, falha_da_extra) = thread::scope(|escopo| {
            let extras: Vec<_> = (1..conexoes)
                .map(|_| escopo.spawn(|| fila.vigiar(self.usar_extra(sessao, fila))))
                .collect();
            let mut principal = fila.vigiar(self.mandar_blocos(conexao, fila));
            while principal.is_ok() && extras.iter().any(|extra| !extra.is_finished()) {
                principal = fila.vigiar(conexao.pausar(Duration::from_millis(5)));
            }
            let extras = extras.into_iter().map(|extra| {
                extra
                    .join()
                    .unwrap_or_else(|panico| panic::resume_unwind(panico))
            });
            let falha_da_extra = extras
                .filter_map(Result::err)
                .min_by_key(|erro| matches!(erro, Erro::Rede(_)));
            (principal, falha_da_extra)
        });
        // Recusa e origem mudada explicam a queda das outras conexões.
        match (principal, falha_da_extra) {
            (Err(Erro::Rede(_)) | Ok(()), Some(falha)) if !matches!(falha, Erro::Rede(_)) => {
                Err(falha)
            }
            (Ok(()), Some(queda)) => {
                // O destino pode fechar as extras antes de o motivo chegar pela principal.
                conexao.pausar(PAUSA_MINIMA)?;
                Err(queda)
            }
            (Ok(()), None) => {
                let livre = *fila.livre.lock().unwrap_or_else(PoisonError::into_inner);
                self.esperar_vez(conexao, fila, livre)
            }
            (principal, _) => principal,
        }
    }

    /// Extra que não abre só deixa o envio mais lento: nenhum bloco saiu por ela.
    fn usar_extra(&self, sessao: IdSessao, fila: &Fila) -> Result<(), Erro> {
        let mut conexao = match self.entrar(sessao) {
            Err(erro) if erro.temporario().is_some() => return Ok(()),
            entrada => entrada?,
        };
        self.mandar_blocos(&mut conexao, fila)?;
        Ok(canal::fechar_escrita(&mut conexao.canal)?)
    }

    fn entrar(&self, sessao: IdSessao) -> Result<Conexao, Erro> {
        let mut conexao = self.conectar()?;
        conexao.escrever(&Quadro::Entrar { sessao })?;
        let aceite = Quadro::Aceite {
            sessao,
            blocos_tenho: 0,
        };
        if conexao.ler(&mut Vec::new())? != aceite {
            return Err(fora_de_hora());
        }
        Ok(conexao)
    }

    /// Pega blocos da fila até ela acabar ou outra conexão falhar.
    fn mandar_blocos(&self, conexao: &mut Conexao, fila: &Fila) -> Result<(), Erro> {
        let divisao = self.origem.divisao;
        let mut bloco = vec![0; divisao.trecho(0).map_or(0, |(_, comprimento)| comprimento)];
        while !fila.parar.load(Ordering::Relaxed) {
            let indice = fila.proximo.fetch_add(1, Ordering::Relaxed);
            let Some((posicao, comprimento)) = divisao.trecho(indice) else {
                break;
            };
            conexao.conferir_recusa()?;
            conexao.manter_viva()?;
            let dados = &mut bloco[..comprimento];
            if let Some(hash) = self.ler_se_falta(fila, indice as usize, posicao, dados)? {
                self.esperar_vez(conexao, fila, self.reservar_vez(fila, comprimento))?;
                if fila.parar.load(Ordering::Relaxed) {
                    break;
                }
                conexao.escrever(&Quadro::Bloco {
                    indice,
                    hash,
                    dados,
                })?;
                for enviados in [&fila.enviados, &self.opcoes.enviados] {
                    enviados.fetch_add(comprimento as u64, Ordering::Relaxed);
                }
            }
            self.progrediu.store(true, Ordering::Relaxed);
            self.opcoes
                .progresso
                .fetch_add(comprimento as u64, Ordering::Relaxed);
        }
        Ok(())
    }

    /// Lê o bloco e devolve o hash dele, ou `None` se o destino já o tem igual.
    fn ler_se_falta(
        &self,
        fila: &Fila,
        indice: usize,
        posicao: u64,
        dados: &mut [u8],
    ) -> Result<Option<Hash>, Erro> {
        let declarado = fila.declarados[indice];
        if declarado.is_some() && declarado.as_ref() == self.hashes[indice].get() {
            return Ok(None);
        }
        thread::sleep(self.opcoes.atraso_teste);
        self.origem.ler(posicao, dados)?;
        let hash = hash_do_bloco(dados);
        if *self.hashes[indice].get_or_init(|| hash) != hash {
            return Err(self.origem.mudou());
        }
        Ok((declarado != Some(hash)).then_some(hash))
    }

    /// Quando este bloco pode sair para a soma das conexões não passar do limite. Tempo parado não vira crédito.
    fn reservar_vez(&self, fila: &Fila, comprimento: usize) -> Instant {
        let agora = Instant::now();
        let Some(limite) = self.opcoes.limite else {
            return agora;
        };
        let mut livre = fila.livre.lock().unwrap_or_else(PoisonError::into_inner);
        let vez = agora.max(*livre);
        *livre = vez + Duration::from_secs_f64(comprimento as f64 / limite as f64);
        vez
    }

    fn esperar_vez(&self, conexao: &mut Conexao, fila: &Fila, vez: Instant) -> Result<(), Erro> {
        while !fila.parar.load(Ordering::Relaxed) {
            let resta = vez.saturating_duration_since(Instant::now());
            if resta.is_zero() {
                break;
            }
            conexao.pausar(resta.min(PASSO))?;
        }
        Ok(())
    }

    /// Espera o `ACEITE` e junta os hashes dos blocos que o destino já tem, por índice.
    fn receber_declarados(
        &self,
        conexao: &mut Conexao,
    ) -> Result<(IdSessao, Vec<Option<Hash>>), Erro> {
        let blocos = self.origem.divisao.blocos();
        let mut corpo = Vec::new();
        let (sessao, mut faltam) = loop {
            match conexao.ler(&mut corpo)? {
                Quadro::Vivo => self.progrediu.store(true, Ordering::Relaxed),
                Quadro::Aceite {
                    sessao,
                    blocos_tenho,
                } if blocos_tenho <= blocos => {
                    break (sessao, blocos_tenho);
                }
                _ => return Err(fora_de_hora()),
            }
        };
        let mut declarados = vec![None; blocos as usize];
        let mut proximo = 0;
        while faltam > 0 {
            match conexao.ler(&mut corpo)? {
                Quadro::Vivo => {}
                Quadro::Tenho { primeiro, hashes } => {
                    let quantos = hashes.len() as u64;
                    let fim = primeiro.saturating_add(quantos);
                    if primeiro < proximo || fim > blocos || quantos > faltam {
                        return Err(fora_de_hora());
                    }
                    for (vaga, hash) in declarados[primeiro as usize..].iter_mut().zip(hashes) {
                        *vaga = Some(*hash);
                    }
                    proximo = fim;
                    faltam -= quantos;
                }
                _ => return Err(fora_de_hora()),
            }
            self.progrediu.store(true, Ordering::Relaxed);
            conexao.manter_viva()?;
        }
        Ok((sessao, declarados))
    }
}

/// O arquivo de origem na versão que está sendo enviada.
struct Origem<'a> {
    caminho: &'a Path,
    arquivo: File,
    versao: Versao,
    divisao: Divisao,
}

/// Dispositivo, inode, tamanho e data de modificação em segundos e nanossegundos.
type Versao = (u64, u64, u64, i64, i64);

impl<'a> Origem<'a> {
    fn abrir(caminho: &'a Path) -> Result<Self, Erro> {
        let explicar = |motivo: &str| Erro::Local(format!("{}: {motivo}", caminho.display()));
        let arquivo = File::open(caminho).map_err(|erro| explicar(&erro.to_string()))?;
        let dados = arquivo
            .metadata()
            .map_err(|erro| explicar(&erro.to_string()))?;
        if !dados.is_file() {
            return Err(explicar("não é um arquivo comum"));
        }
        let divisao =
            Divisao::escolher(dados.len()).map_err(|_| explicar("passa do limite de 16 TiB"))?;
        Ok(Self {
            caminho,
            arquivo,
            versao: versao(&dados),
            divisao,
        })
    }

    /// Confere pelo caminho, e não pelo arquivo aberto, para ver também a troca por outro arquivo.
    fn conferir(&self) -> Result<(), Erro> {
        if fs::metadata(self.caminho).is_ok_and(|dados| versao(&dados) == self.versao) {
            return Ok(());
        }
        Err(self.mudou())
    }

    fn mudou(&self) -> Erro {
        Erro::OrigemMudou(format!(
            "{} mudou durante o envio; repita o comando para enviar a versão atual",
            self.caminho.display()
        ))
    }

    /// A conferência vem antes do erro de leitura: arquivo cortado no meio do envio é origem que mudou.
    fn ler(&self, posicao: u64, dados: &mut [u8]) -> Result<(), Erro> {
        let lido = self.arquivo.read_exact_at(dados, posicao);
        self.conferir()?;
        lido.map_err(|erro| Erro::Local(format!("{}: {erro}", self.caminho.display())))
    }
}

fn versao(dados: &Metadata) -> Versao {
    (
        dados.dev(),
        dados.ino(),
        dados.len(),
        dados.mtime(),
        dados.mtime_nsec(),
    )
}

struct Conexao {
    canal: CanalDoEmissor,
    intervalo_vivo: Duration,
    ultimo_envio: Instant,
}

impl Conexao {
    /// O `ERRO` que o destino mandou antes de a escrita falhar vale mais que a falha.
    fn escrever(&mut self, quadro: &Quadro<'_>) -> Result<(), Erro> {
        if let Err(erro) = canal::escrever(&mut self.canal, quadro) {
            self.conferir_recusa()?;
            return Err(erro.into());
        }
        self.ultimo_envio = Instant::now();
        Ok(())
    }

    /// Espera o próximo quadro. `ERRO` vira recusa.
    fn ler<'c>(&mut self, corpo: &'c mut Vec<u8>) -> Result<Quadro<'c>, Erro> {
        match quadro::ler(&mut self.canal, Limite::SemBloco, corpo)? {
            Quadro::Erro { codigo, mensagem } => {
                Err(Erro::Recusado(Recusa::nova(codigo, mensagem)))
            }
            quadro => Ok(quadro),
        }
    }

    /// Vê, sem bloquear, se o destino recusou ou fechou a conexão. Só vale na fase de blocos, em que ele não tem
    /// outra coisa para mandar.
    fn conferir_recusa(&mut self) -> Result<(), Erro> {
        while self.chegou_dado()? {
            if self.ler(&mut Vec::new())? != Quadro::Vivo {
                return Err(fora_de_hora());
            }
        }
        Ok(())
    }

    fn chegou_dado(&mut self) -> io::Result<bool> {
        loop {
            let estado = self
                .canal
                .conn
                .process_new_packets()
                .map_err(|erro| io::Error::new(io::ErrorKind::InvalidData, erro))?;
            if estado.plaintext_bytes_to_read() > 0 {
                return Ok(true);
            }
            self.canal.sock.set_nonblocking(true)?;
            let lido = self.canal.conn.read_tls(&mut self.canal.sock);
            self.canal.sock.set_nonblocking(false)?;
            match lido {
                Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
                Ok(_) => {}
                Err(erro) if erro.kind() == io::ErrorKind::WouldBlock => return Ok(false),
                Err(erro) => return Err(erro),
            }
        }
    }

    fn manter_viva(&mut self) -> Result<(), Erro> {
        if self.ultimo_envio.elapsed() < self.intervalo_vivo {
            return Ok(());
        }
        self.escrever(&Quadro::Vivo)
    }

    fn pausar(&mut self, duracao: Duration) -> Result<(), Erro> {
        let inicio = Instant::now();
        loop {
            let resta = duracao.saturating_sub(inicio.elapsed());
            if resta.is_zero() {
                return Ok(());
            }
            thread::sleep(resta.min(self.intervalo_vivo));
            self.conferir_recusa()?;
            self.manter_viva()?;
        }
    }
}

fn nome_no_destino(origem: &Path, escolhido: Option<&str>) -> Result<String, Erro> {
    let nome = escolhido
        .or_else(|| origem.file_name()?.to_str())
        .ok_or_else(|| {
            Erro::Local(format!(
                "{} não tem nome em UTF-8; escolha um com --nome",
                origem.display()
            ))
        })?;
    nome::validar(nome)
        .map_err(|motivo| Erro::Local(format!("{motivo}; escolha outro com --nome")))?;
    Ok(nome.to_string())
}

fn conectar(bilhete: &Bilhete, prazo: Duration) -> Result<CanalDoEmissor, Erro> {
    let mut ultimo = io::Error::new(io::ErrorKind::NotFound, "o endereço do bilhete não existe");
    for endereco in (bilhete.host.as_str(), bilhete.porta).to_socket_addrs()? {
        match TcpStream::connect_timeout(&endereco, prazo) {
            Ok(tcp) => return Ok(canal::conectar(tcp, bilhete.pino, prazo)?),
            Err(erro) => ultimo = erro,
        }
    }
    Err(ultimo.into())
}

fn fora_de_hora() -> Erro {
    Erro::Recusado(Recusa::nova(
        codigo::QUADRO_INVALIDO,
        "o destino mandou um quadro fora de hora",
    ))
}
