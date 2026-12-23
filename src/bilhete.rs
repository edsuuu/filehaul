use std::fmt::{self, Write};
use std::net::Ipv6Addr;
use std::str::FromStr;

const PREFIXO: &str = "filehaul1://";

pub type Token = [u8; 16];

/// Endereço, pino e token do receptor. Sem `Debug`: o token é segredo e não pode cair em log.
#[derive(Clone, PartialEq, Eq)]
pub struct Bilhete {
    pub host: String,
    pub porta: u16,
    pub pino: [u8; 32],
    pub token: Token,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BilheteInvalido;

impl fmt::Display for BilheteInvalido {
    fn fmt(&self, saida: &mut fmt::Formatter<'_>) -> fmt::Result {
        saida.write_str("bilhete inválido: copie a linha inteira que o receptor mostrou, de filehaul1:// até o fim")
    }
}

impl std::error::Error for BilheteInvalido {}

impl fmt::Display for Bilhete {
    fn fmt(&self, saida: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            host,
            porta,
            pino,
            token,
        } = self;
        let (abre, fecha) = if host.contains(':') {
            ("[", "]")
        } else {
            ("", "")
        };
        write!(
            saida,
            "{PREFIXO}{abre}{host}{fecha}:{porta}/{}{}",
            para_hex(pino),
            para_hex(token)
        )
    }
}

impl FromStr for Bilhete {
    type Err = BilheteInvalido;

    /// Só a forma canônica vale: hex minúsculo, porta sem zero à esquerda.
    fn from_str(texto: &str) -> Result<Self, BilheteInvalido> {
        let ler = || {
            let (endereco, segredo) = texto.strip_prefix(PREFIXO)?.split_once('/')?;
            let (host, porta) = separar_endereco(endereco)?;
            let segredo = de_hex(segredo)?;
            let (pino, token) = segredo.split_first_chunk()?;
            Some(Self {
                host,
                porta: porta?,
                pino: *pino,
                token: token.try_into().ok()?,
            })
        };
        ler()
            .filter(|bilhete| bilhete.to_string() == texto)
            .ok_or(BilheteInvalido)
    }
}

/// Lê `HOST[:PORTA]`, com IPv6 entre colchetes. O host sai sem os colchetes.
pub fn separar_endereco(texto: &str) -> Option<(String, Option<u16>)> {
    let (host, resto) = match texto.strip_prefix('[') {
        Some(resto) => {
            let (host, resto) = resto.split_once(']')?;
            host.parse::<Ipv6Addr>().ok()?;
            (host, resto)
        }
        None => {
            let (host, resto) = texto.split_at(texto.find(':').unwrap_or(texto.len()));
            let valido =
                |letra: u8| letra.is_ascii_alphanumeric() || letra == b'.' || letra == b'-';
            if host.is_empty() || !host.bytes().all(valido) {
                return None;
            }
            (host, resto)
        }
    };
    if resto.is_empty() {
        return Some((host.to_string(), None));
    }
    let porta: u16 = resto.strip_prefix(':')?.parse().ok()?;
    (porta != 0).then(|| (host.to_string(), Some(porta)))
}

pub fn para_hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut texto, byte| {
            let _ = write!(texto, "{byte:02x}");
            texto
        })
}

pub fn de_hex(texto: &str) -> Option<Vec<u8>> {
    let (pares, []) = texto.as_bytes().as_chunks::<2>() else {
        return None;
    };
    let digito = |byte: u8| char::from(byte).to_digit(16);
    pares
        .iter()
        .map(|&[alto, baixo]| Some((digito(alto)? << 4 | digito(baixo)?) as u8))
        .collect()
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn ida_e_volta() {
        let segredo = "0123456789abcdef".repeat(6);
        for endereco in ["127.0.0.1:4210", "[::1]:1", "casa-1.exemplo:65535"] {
            let texto = format!("filehaul1://{endereco}/{segredo}");
            assert!(
                texto
                    .parse::<Bilhete>()
                    .is_ok_and(|bilhete| bilhete.to_string() == texto),
                "{texto}"
            );
        }
    }

    #[test]
    fn recusa_forma_errada() {
        let segredo = "0123456789abcdef".repeat(6);
        let errados = [
            String::new(),
            format!("filehaul2://a:1/{segredo}"),
            format!("filehaul1://a/{segredo}"),
            format!("filehaul1://a:0/{segredo}"),
            format!("filehaul1://a:+1/{segredo}"),
            format!("filehaul1://:1/{segredo}"),
            format!("filehaul1://::1:1/{segredo}"),
            format!("filehaul1://a b:1/{segredo}"),
            format!("filehaul1://a:1/{segredo}0"),
            format!("filehaul1://a:1/{}", &segredo[2..]),
            format!("filehaul1://a:1/{}", segredo.to_uppercase()),
            format!("filehaul1://a:1/é{}", &segredo[2..]),
        ];
        for texto in errados {
            assert!(texto.parse::<Bilhete>().is_err(), "{texto}");
        }
    }
}
