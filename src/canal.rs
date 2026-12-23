use crate::bilhete::{Token, de_hex, para_hex};
use crate::integridade::Hash;
use crate::quadro::{Quadro, Recusa};
use rustls::client::Resumption;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, aws_lc_rs, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use rustls::server::NoServerSessionStorage;
use rustls::{
    CertificateError, ClientConfig, ClientConnection, ConnectionCommon, DigitallySignedStruct,
    Error, PeerIncompatible, ServerConfig, ServerConnection, SideData, SignatureScheme,
    StreamOwned,
};
use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::ops::DerefMut;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

const ALPN: &[u8] = b"filehaul/1";
const ARQUIVO_DA_IDENTIDADE: &str = "identidade";
const FORMATO_DA_IDENTIDADE: &str = "filehaul-identidade-1";

pub type CanalDoReceptor = StreamOwned<ServerConnection, TcpStream>;
pub type CanalDoEmissor = StreamOwned<ClientConnection, TcpStream>;

/// Certificado, chave privada e token do receptor. Sem `Debug`: são segredos.
pub struct Identidade {
    certificado: Vec<u8>,
    chave: Vec<u8>,
    pub token: Token,
}

impl Identidade {
    /// # Errors
    /// Falha do gerador aleatório ou da geração do certificado.
    pub fn nova() -> io::Result<Self> {
        let par = rcgen::generate_simple_self_signed(vec!["filehaul".to_string()])
            .map_err(io::Error::other)?;
        Ok(Self {
            certificado: par.cert.der().to_vec(),
            chave: par.signing_key.serialize_der(),
            token: aleatorio()?,
        })
    }

    /// Lê a identidade da pasta, ou cria uma quando ela não existe ou quando `trocar` é pedido.
    ///
    /// # Errors
    /// Arquivo ilegível ou estragado, ou pasta sem permissão de escrita.
    pub fn abrir(pasta: &Path, trocar: bool) -> io::Result<Self> {
        let caminho = pasta.join(ARQUIVO_DA_IDENTIDADE);
        if !trocar {
            match fs::read_to_string(&caminho) {
                Ok(texto) => {
                    return Self::interpretar(&texto).ok_or_else(|| {
                        io::Error::new(
                            io::ErrorKind::InvalidData,
                            format!(
                                "{} está estragado; use --novo-bilhete para criar outro",
                                caminho.display()
                            ),
                        )
                    });
                }
                Err(erro) if erro.kind() != io::ErrorKind::NotFound => return Err(erro),
                Err(_) => {}
            }
        }
        let identidade = Self::nova()?;
        identidade.guardar(pasta)?;
        Ok(identidade)
    }

    pub fn pino(&self) -> Hash {
        pino_de(&self.certificado)
    }

    fn interpretar(texto: &str) -> Option<Self> {
        let mut linhas = texto.lines();
        if linhas.next() != Some(FORMATO_DA_IDENTIDADE) {
            return None;
        }
        let certificado = de_hex(linhas.next()?)?;
        let chave = de_hex(linhas.next()?)?;
        let token = de_hex(linhas.next()?)?.try_into().ok()?;
        Some(Self {
            certificado,
            chave,
            token,
        })
    }

    fn guardar(&self, pasta: &Path) -> io::Result<()> {
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(pasta)?;
        let provisorio = pasta.join(format!(
            "{ARQUIVO_DA_IDENTIDADE}.{}",
            para_hex(&aleatorio::<8>()?)
        ));
        let mut arquivo = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&provisorio)?;
        let [certificado, chave] = [&self.certificado, &self.chave].map(|bytes| para_hex(bytes));
        writeln!(
            arquivo,
            "{FORMATO_DA_IDENTIDADE}\n{certificado}\n{chave}\n{}",
            para_hex(&self.token)
        )?;
        arquivo.sync_all()?;
        fs::rename(&provisorio, pasta.join(ARQUIVO_DA_IDENTIDADE))
    }
}

/// # Errors
/// Falha do gerador aleatório do sistema.
pub fn aleatorio<const N: usize>() -> io::Result<[u8; N]> {
    let mut bytes = [0; N];
    aws_lc_rs::default_provider()
        .secure_random
        .fill(&mut bytes)
        .map_err(|_| io::Error::other("o gerador aleatório do sistema falhou"))?;
    Ok(bytes)
}

/// # Errors
/// Certificado e chave que não formam um par.
pub fn configurar_receptor(identidade: &Identidade) -> io::Result<Arc<ServerConfig>> {
    let certificado = CertificateDer::from(identidade.certificado.clone());
    let chave = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(identidade.chave.clone()));
    let mut configuracao =
        ServerConfig::builder_with_provider(Arc::new(aws_lc_rs::default_provider()))
            .with_protocol_versions(&[&rustls::version::TLS13])
            .and_then(|construtor| {
                construtor
                    .with_no_client_auth()
                    .with_single_cert(vec![certificado], chave)
            })
            .map_err(io::Error::other)?;
    configuracao.alpn_protocols = vec![ALPN.to_vec()];
    configuracao.session_storage = Arc::new(NoServerSessionStorage {});
    configuracao.send_tls13_tickets = 0;
    Ok(Arc::new(configuracao))
}

/// Fecha o handshake numa conexão recebida. `prazo` vale para cada leitura e cada escrita no socket.
///
/// # Errors
/// Erro de rede ou de TLS, ou cliente que não fala `filehaul/1`.
pub fn aceitar(
    tcp: TcpStream,
    configuracao: Arc<ServerConfig>,
    prazo: Duration,
) -> io::Result<CanalDoReceptor> {
    preparar(&tcp, prazo)?;
    let conexao = ServerConnection::new(configuracao).map_err(io::Error::other)?;
    let mut canal = StreamOwned::new(conexao, tcp);
    while canal.conn.is_handshaking() {
        canal.conn.complete_io(&mut canal.sock)?;
    }
    exigir_alpn(canal.conn.alpn_protocol())?;
    Ok(canal)
}

/// Fecha o handshake com o receptor dono do pino.
///
/// # Errors
/// Erro de rede ou de TLS. Quando o outro lado não é o dono do pino, [`destino_e_outro`] reconhece o erro.
pub fn conectar(tcp: TcpStream, pino: Hash, prazo: Duration) -> io::Result<CanalDoEmissor> {
    preparar(&tcp, prazo)?;
    let provedor = Arc::new(aws_lc_rs::default_provider());
    let mut configuracao = ClientConfig::builder_with_provider(Arc::clone(&provedor))
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(io::Error::other)?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(VerificadorDePino { pino, provedor }))
        .with_no_client_auth();
    configuracao.alpn_protocols = vec![ALPN.to_vec()];
    configuracao.resumption = Resumption::disabled();
    configuracao.enable_sni = false;
    let nome = ServerName::try_from("filehaul").map_err(io::Error::other)?;
    let conexao = ClientConnection::new(Arc::new(configuracao), nome).map_err(io::Error::other)?;
    let mut canal = StreamOwned::new(conexao, tcp);
    while canal.conn.is_handshaking() {
        canal.conn.complete_io(&mut canal.sock)?;
    }
    exigir_alpn(canal.conn.alpn_protocol())?;
    Ok(canal)
}

/// Escreve um quadro, com o prazo do socket valendo uma vez só.
///
/// # Errors
/// Erro de rede ou prazo estourado. A conexão não serve mais para escrever.
pub fn escrever<C, L>(canal: &mut StreamOwned<C, TcpStream>, quadro: &Quadro<'_>) -> io::Result<()>
where
    C: DerefMut<Target = ConnectionCommon<L>>,
    L: SideData,
{
    quadro.escrever(&mut SoEscrita(canal))
}

/// Avisa o outro lado de que nada mais será escrito.
///
/// # Errors
/// Erro de rede.
pub fn fechar_escrita<C, L>(canal: &mut StreamOwned<C, TcpStream>) -> io::Result<()>
where
    C: DerefMut<Target = ConnectionCommon<L>>,
    L: SideData,
{
    canal.conn.send_close_notify();
    SoEscrita(canal).flush()?;
    canal.sock.shutdown(Shutdown::Write)
}

/// Manda o `ERRO`, fecha a escrita e descarta o que chegar: fechar com dado por ler vira reset e apaga o aviso.
///
/// # Errors
/// Erro de rede. O outro lado vê a conexão cair.
pub fn entregar_erro<C, L>(canal: &mut StreamOwned<C, TcpStream>, recusa: &Recusa) -> io::Result<()>
where
    C: DerefMut<Target = ConnectionCommon<L>>,
    L: SideData,
{
    let quadro = Quadro::Erro {
        codigo: recusa.codigo,
        mensagem: &recusa.mensagem,
    };
    escrever(canal, &quadro)?;
    fechar_escrita(canal)?;
    let prazo = canal.sock.read_timeout()?.unwrap_or_default();
    let inicio = Instant::now();
    let mut descarte = vec![0; 64 << 10];
    loop {
        let resta = prazo.saturating_sub(inicio.elapsed());
        if resta.is_zero() {
            return Ok(());
        }
        canal.sock.set_read_timeout(Some(resta))?;
        if canal.sock.read(&mut descarte)? == 0 {
            return Ok(());
        }
    }
}

/// Escrita do canal sem passar pela leitura.
///
/// No `rustls`, a escrita que estoura o prazo ainda espera uma leitura, e o erro só aparece na escrita seguinte: a
/// queda levava quatro prazos para ser vista.
struct SoEscrita<'a, C>(&'a mut StreamOwned<C, TcpStream>);

impl<C, L> Write for SoEscrita<'_, C>
where
    C: DerefMut<Target = ConnectionCommon<L>>,
    L: SideData,
{
    fn write(&mut self, dados: &[u8]) -> io::Result<usize> {
        self.flush()?;
        self.0.conn.writer().write(dados)
    }

    fn flush(&mut self) -> io::Result<()> {
        while self.0.conn.wants_write() {
            match self.0.conn.write_tls(&mut self.0.sock) {
                Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
                Ok(_) => {}
                Err(erro) if erro.kind() == io::ErrorKind::Interrupted => {}
                Err(erro) => return Err(erro),
            }
        }
        Ok(())
    }
}

/// O erro diz que o outro lado não apresentou o certificado do pino ou não tem a chave dele.
pub fn destino_e_outro(erro: &io::Error) -> bool {
    let interno = erro
        .get_ref()
        .and_then(|interno| interno.downcast_ref::<Error>());
    matches!(interno, Some(Error::InvalidCertificate(_)))
}

fn preparar(tcp: &TcpStream, prazo: Duration) -> io::Result<()> {
    tcp.set_nodelay(true)?;
    tcp.set_read_timeout(Some(prazo))?;
    tcp.set_write_timeout(Some(prazo))
}

fn exigir_alpn(combinado: Option<&[u8]>) -> io::Result<()> {
    if combinado != Some(ALPN) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "o outro lado não fala filehaul/1",
        ));
    }
    Ok(())
}

fn pino_de(certificado: &[u8]) -> Hash {
    *blake3::hash(certificado).as_bytes()
}

#[derive(Debug)]
struct VerificadorDePino {
    pino: Hash,
    provedor: Arc<CryptoProvider>,
}

impl ServerCertVerifier for VerificadorDePino {
    fn verify_server_cert(
        &self,
        certificado: &CertificateDer<'_>,
        _intermediarios: &[CertificateDer<'_>],
        _nome: &ServerName<'_>,
        _ocsp: &[u8],
        _agora: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        if pino_de(certificado) != self.pino {
            return Err(Error::InvalidCertificate(
                CertificateError::ApplicationVerificationFailure,
            ));
        }
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _mensagem: &[u8],
        _certificado: &CertificateDer<'_>,
        _assinatura: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        Err(Error::PeerIncompatible(PeerIncompatible::Tls12NotOffered))
    }

    fn verify_tls13_signature(
        &self,
        mensagem: &[u8],
        certificado: &CertificateDer<'_>,
        assinatura: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        verify_tls13_signature(
            mensagem,
            certificado,
            assinatura,
            &self.provedor.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provedor
            .signature_verification_algorithms
            .supported_schemes()
    }
}
