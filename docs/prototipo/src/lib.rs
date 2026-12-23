// Protótipo descartável: pino de certificado + TLS 1.3, compartilhado por tcp.rs e quic.rs.
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{aws_lc_rs, verify_tls13_signature, CryptoProvider};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, Error, ServerConfig, SignatureScheme};
use std::sync::Arc;

pub const BLOCO: usize = 4 << 20;

#[derive(Debug)]
struct Pino {
    digital: [u8; 32],
    provedor: Arc<CryptoProvider>,
}

impl ServerCertVerifier for Pino {
    fn verify_server_cert(
        &self,
        folha: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        if *blake3::hash(folha).as_bytes() == self.digital {
            return Ok(ServerCertVerified::assertion());
        }
        Err(Error::General("certificado nao bate com o pino".into()))
    }
    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        Err(Error::General("so TLS 1.3".into()))
    }
    fn verify_tls13_signature(
        &self,
        msg: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        verify_tls13_signature(msg, cert, dss, &self.provedor.signature_verification_algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provedor.signature_verification_algorithms.supported_schemes()
    }
}

pub fn servidor() -> (ServerConfig, [u8; 32]) {
    let par = rcgen::generate_simple_self_signed(vec!["filehaul".to_string()]).unwrap();
    let cert = par.cert.der().clone();
    let digital = *blake3::hash(&cert).as_bytes();
    let chave = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(par.signing_key.serialize_der()));
    let mut cfg = ServerConfig::builder_with_provider(Arc::new(aws_lc_rs::default_provider()))
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![cert], chave)
        .unwrap();
    cfg.alpn_protocols = vec![b"filehaul/1".to_vec()];
    (cfg, digital)
}

pub fn cliente(digital: [u8; 32]) -> ClientConfig {
    let provedor = Arc::new(aws_lc_rs::default_provider());
    let mut cfg = ClientConfig::builder_with_provider(provedor.clone())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(Pino { digital, provedor }))
        .with_no_client_auth();
    cfg.alpn_protocols = vec![b"filehaul/1".to_vec()];
    cfg
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

pub fn de_hex(s: &str) -> [u8; 32] {
    let mut o = [0u8; 32];
    for (i, o) in o.iter_mut().enumerate() {
        *o = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).unwrap();
    }
    o
}
