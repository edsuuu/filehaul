use crate::integridade::{Divisao, ErroDivisao, Hash};
use crate::nome;
use std::fmt;
use std::io::{self, Read, Write};

pub const CORPO_MAXIMO: usize = 64 << 10;
pub const HASHES_POR_TENHO: usize = 1024;
const CABECALHO_DO_BLOCO: usize = 40;
const MENSAGEM_MAXIMA: usize = 255;

pub type IdSessao = [u8; 16];

/// Códigos do quadro `ERRO`. Números soltos, e não um enum, porque o outro lado pode mandar um código novo.
pub mod codigo {
    pub const NAO_AUTORIZADO: u16 = 1;
    pub const NOME_INVALIDO: u16 = 2;
    pub const JA_EXISTE: u16 = 3;
    pub const OCUPADO: u16 = 4;
    pub const GRANDE_DEMAIS: u16 = 5;
    pub const SEM_ESPACO: u16 = 6;
    pub const QUADRO_INVALIDO: u16 = 7;
    pub const BLOCO_INVALIDO: u16 = 8;
    pub const RAIZ_DIFERENTE: u16 = 9;
    pub const INCOMPLETO: u16 = 10;
    pub const ORIGEM_MUDOU: u16 = 11;
    pub const INTERNO: u16 = 12;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Quadro<'a> {
    Ola {
        token: [u8; 16],
    },
    Oferta {
        tamanho: u64,
        bloco: u32,
        nome: &'a str,
    },
    Aceite {
        sessao: IdSessao,
        blocos_tenho: u64,
    },
    Tenho {
        primeiro: u64,
        hashes: &'a [Hash],
    },
    Entrar {
        sessao: IdSessao,
    },
    Bloco {
        indice: u64,
        hash: Hash,
        dados: &'a [u8],
    },
    Fim {
        raiz: Hash,
    },
    Concluido {
        raiz: Hash,
    },
    Vivo,
    Erro {
        codigo: u16,
        mensagem: &'a str,
    },
}

/// O que a conexão aceita ler no estado em que está.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Limite {
    /// Antes de o token conferir: só `OLA`, com corpo de 16 bytes.
    SoOla,
    /// Todos os quadros, menos `BLOCO`.
    SemBloco,
    /// Todos os quadros, com `BLOCO` de até este tanto de dados.
    ComBloco(u32),
}

/// Um motivo para encerrar a conexão, no formato que viaja no quadro `ERRO`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recusa {
    pub codigo: u16,
    pub mensagem: String,
}

impl Recusa {
    pub fn nova(codigo: u16, mensagem: impl Into<String>) -> Self {
        Self {
            codigo,
            mensagem: mensagem.into(),
        }
    }

    fn quadro(mensagem: &str) -> Self {
        Self::nova(codigo::QUADRO_INVALIDO, mensagem)
    }
}

#[derive(Debug)]
pub enum Falha {
    Rede(io::Error),
    Recusa(Recusa),
}

impl fmt::Display for Falha {
    fn fmt(&self, saida: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Rede(erro) => write!(saida, "{erro}"),
            Self::Recusa(recusa) => write!(saida, "{} (código {})", recusa.mensagem, recusa.codigo),
        }
    }
}

impl std::error::Error for Falha {}

impl From<io::Error> for Falha {
    fn from(erro: io::Error) -> Self {
        Self::Rede(erro)
    }
}

impl From<Recusa> for Falha {
    fn from(recusa: Recusa) -> Self {
        Self::Recusa(recusa)
    }
}

/// Lê um quadro. `corpo` é reaproveitado entre chamadas e só cresce depois de o comprimento passar pelo limite.
///
/// # Errors
/// `Falha::Rede` em erro de leitura; `Falha::Recusa` em quadro que o estado da conexão não aceita.
pub fn ler<'a>(
    leitor: &mut impl Read,
    limite: Limite,
    corpo: &'a mut Vec<u8>,
) -> Result<Quadro<'a>, Falha> {
    let mut cabecalho = [0; 5];
    leitor.read_exact(&mut cabecalho)?;
    let [tipo, comprimento @ ..] = cabecalho;
    let comprimento = u32::from_be_bytes(comprimento) as usize;
    let aceito = match (limite, tipo) {
        (Limite::SoOla, _) => tipo == 0x01 && comprimento == 16,
        (Limite::SemBloco, 0x06) => false,
        (Limite::ComBloco(bloco), 0x06) => comprimento <= bloco as usize + CABECALHO_DO_BLOCO,
        _ => comprimento <= CORPO_MAXIMO,
    };
    if !aceito {
        return Err(Recusa::quadro("quadro fora de hora ou acima do limite").into());
    }
    if corpo.len() < comprimento {
        // `resize` sozinho dobra a capacidade e passaria do limite do quadro.
        corpo.reserve_exact(comprimento - corpo.len());
        corpo.resize(comprimento, 0);
    }
    let corpo = &mut corpo[..comprimento];
    leitor.read_exact(corpo)?;
    Ok(interpretar(tipo, corpo)?)
}

fn interpretar(tipo: u8, corpo: &[u8]) -> Result<Quadro<'_>, Recusa> {
    let quadro = match tipo {
        0x01 => Quadro::Ola {
            token: exato(corpo)?,
        },
        0x02 => {
            let (tamanho, resto) = partir(corpo)?;
            let (bloco, resto) = partir(resto)?;
            let (comprimento, nome) = partir(resto)?;
            if usize::from(u16::from_be_bytes(comprimento)) != nome.len() {
                return Err(Recusa::quadro("comprimento do nome não confere"));
            }
            let nome = std::str::from_utf8(nome)
                .map_err(|_| Recusa::nova(codigo::NOME_INVALIDO, "o nome não é UTF-8 válido"))?;
            Quadro::Oferta {
                tamanho: u64::from_be_bytes(tamanho),
                bloco: u32::from_be_bytes(bloco),
                nome,
            }
        }
        0x03 => {
            let (sessao, resto) = partir(corpo)?;
            Quadro::Aceite {
                sessao,
                blocos_tenho: u64::from_be_bytes(exato(resto)?),
            }
        }
        0x04 => {
            let (primeiro, resto) = partir(corpo)?;
            let (hashes, sobra) = resto.as_chunks();
            if !sobra.is_empty() || !(1..=HASHES_POR_TENHO).contains(&hashes.len()) {
                return Err(Recusa::quadro("lista de hashes inválida"));
            }
            Quadro::Tenho {
                primeiro: u64::from_be_bytes(primeiro),
                hashes,
            }
        }
        0x05 => Quadro::Entrar {
            sessao: exato(corpo)?,
        },
        0x06 => {
            let (indice, resto) = partir(corpo)?;
            let (hash, dados) = partir(resto)?;
            Quadro::Bloco {
                indice: u64::from_be_bytes(indice),
                hash,
                dados,
            }
        }
        0x07 => Quadro::Fim {
            raiz: exato(corpo)?,
        },
        0x08 => Quadro::Concluido {
            raiz: exato(corpo)?,
        },
        0x09 if corpo.is_empty() => Quadro::Vivo,
        0x7F => {
            let (codigo, mensagem) = partir(corpo)?;
            match std::str::from_utf8(mensagem) {
                Ok(mensagem) if mensagem.len() <= MENSAGEM_MAXIMA => Quadro::Erro {
                    codigo: u16::from_be_bytes(codigo),
                    mensagem,
                },
                _ => return Err(Recusa::quadro("mensagem de erro inválida")),
            }
        }
        _ => return Err(Recusa::quadro("quadro desconhecido")),
    };
    Ok(quadro)
}

fn partir<const N: usize>(corpo: &[u8]) -> Result<([u8; N], &[u8]), Recusa> {
    let (inicio, resto) = corpo
        .split_first_chunk()
        .ok_or_else(|| Recusa::quadro("quadro curto demais"))?;
    Ok((*inicio, resto))
}

fn exato<const N: usize>(corpo: &[u8]) -> Result<[u8; N], Recusa> {
    corpo
        .try_into()
        .map_err(|_| Recusa::quadro("quadro com comprimento errado"))
}

/// Confere os três campos da `OFERTA`, antes de tocar no disco ou reservar a tabela de hashes.
///
/// # Errors
/// Nome recusado, tamanho de bloco inválido ou blocos demais, com o código que vai no `ERRO`.
pub fn conferir_oferta(tamanho: u64, bloco: u32, nome: &str) -> Result<Divisao, Recusa> {
    nome::validar(nome).map_err(|motivo| Recusa::nova(codigo::NOME_INVALIDO, motivo))?;
    Divisao::nova(tamanho, bloco).map_err(|erro| match erro {
        ErroDivisao::BlocoInvalido => {
            Recusa::nova(codigo::QUADRO_INVALIDO, "tamanho de bloco inválido")
        }
        ErroDivisao::GrandeDemais => Recusa::nova(
            codigo::GRANDE_DEMAIS,
            "arquivo grande demais para esse bloco",
        ),
    })
}

impl Quadro<'_> {
    /// # Errors
    /// Erro de escrita, ou corpo que não cabe no comprimento de 32 bits.
    pub fn escrever(&self, escritor: &mut impl Write) -> io::Result<()> {
        let mut corpo = Vec::new();
        let mut dados: &[u8] = &[];
        let tipo = match self {
            Self::Ola { token } => {
                corpo.extend(token);
                0x01
            }
            Self::Oferta {
                tamanho,
                bloco,
                nome,
            } => {
                let comprimento = u16::try_from(nome.len()).map_err(io::Error::other)?;
                corpo.extend(tamanho.to_be_bytes());
                corpo.extend(bloco.to_be_bytes());
                corpo.extend(comprimento.to_be_bytes());
                dados = nome.as_bytes();
                0x02
            }
            Self::Aceite {
                sessao,
                blocos_tenho,
            } => {
                corpo.extend(sessao);
                corpo.extend(blocos_tenho.to_be_bytes());
                0x03
            }
            Self::Tenho { primeiro, hashes } => {
                corpo.extend(primeiro.to_be_bytes());
                dados = hashes.as_flattened();
                0x04
            }
            Self::Entrar { sessao } => {
                corpo.extend(sessao);
                0x05
            }
            Self::Bloco {
                indice,
                hash,
                dados: bloco,
            } => {
                corpo.extend(indice.to_be_bytes());
                corpo.extend(hash);
                dados = bloco;
                0x06
            }
            Self::Fim { raiz } => {
                corpo.extend(raiz);
                0x07
            }
            Self::Concluido { raiz } => {
                corpo.extend(raiz);
                0x08
            }
            Self::Vivo => 0x09,
            Self::Erro { codigo, mensagem } => {
                corpo.extend(codigo.to_be_bytes());
                dados = &mensagem.as_bytes()[..mensagem.floor_char_boundary(MENSAGEM_MAXIMA)];
                0x7F
            }
        };
        let comprimento = u32::try_from(corpo.len() + dados.len()).map_err(io::Error::other)?;
        let mut inicio = Vec::with_capacity(5 + corpo.len());
        inicio.push(tipo);
        inicio.extend(comprimento.to_be_bytes());
        inicio.extend(corpo);
        escritor.write_all(&inicio)?;
        escritor.write_all(dados)?;
        escritor.flush()
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    fn codigo_da_recusa(mut bytes: &[u8], limite: Limite, corpo: &mut Vec<u8>) -> u16 {
        match ler(&mut bytes, limite, corpo) {
            Err(Falha::Recusa(recusa)) => recusa.codigo,
            outro => panic!("devia recusar: {outro:?}"),
        }
    }

    #[test]
    fn ida_e_volta() {
        let quadros = [
            Quadro::Ola { token: [1; 16] },
            Quadro::Oferta {
                tamanho: 5,
                bloco: 65536,
                nome: "férias.mkv",
            },
            Quadro::Aceite {
                sessao: [2; 16],
                blocos_tenho: 3,
            },
            Quadro::Tenho {
                primeiro: 9,
                hashes: &[[3; 32], [4; 32]],
            },
            Quadro::Entrar { sessao: [5; 16] },
            Quadro::Bloco {
                indice: 6,
                hash: [7; 32],
                dados: b"dados",
            },
            Quadro::Fim { raiz: [8; 32] },
            Quadro::Concluido { raiz: [9; 32] },
            Quadro::Vivo,
            Quadro::Erro {
                codigo: 4,
                mensagem: "ocupado",
            },
        ];
        let mut bytes = Vec::new();
        for quadro in &quadros {
            quadro.escrever(&mut bytes).unwrap();
        }
        let mut leitor = bytes.as_slice();
        let mut corpo = Vec::new();
        for quadro in &quadros {
            assert_eq!(
                ler(&mut leitor, Limite::ComBloco(65536), &mut corpo).unwrap(),
                *quadro
            );
        }
        assert!(leitor.is_empty());
    }

    #[test]
    fn comprimento_acima_do_limite_nao_aloca() {
        let mut corpo = Vec::new();
        for (bytes, limite) in [
            ([0x01, 0, 0, 0, 17], Limite::SoOla),
            ([0x01, 0, 0, 0, 15], Limite::SoOla),
            ([0x09, 0, 0, 0, 0], Limite::SoOla),
            ([0x06, 0, 0, 0, 40], Limite::SemBloco),
            ([0x06, 0, 1, 0, 41], Limite::ComBloco(65536)),
            ([0x02, 0, 1, 0, 1], Limite::SemBloco),
            ([0x02, 255, 255, 255, 255], Limite::ComBloco(65536)),
        ] {
            assert_eq!(
                codigo_da_recusa(&bytes, limite, &mut corpo),
                codigo::QUADRO_INVALIDO,
                "{bytes:?}"
            );
        }
        assert_eq!(corpo.capacity(), 0);
    }

    #[test]
    fn nome_que_nao_e_utf8_e_nome_invalido() {
        let bytes = [&[0x02, 0, 0, 0, 15][..], &[0; 12], &[0, 1, 0xFF]].concat();
        assert_eq!(
            codigo_da_recusa(&bytes, Limite::SemBloco, &mut Vec::new()),
            codigo::NOME_INVALIDO
        );
    }

    #[test]
    fn mensagem_longa_e_cortada_sem_partir_letra() {
        let mut bytes = Vec::new();
        Quadro::Erro {
            codigo: 1,
            mensagem: &"é".repeat(200),
        }
        .escrever(&mut bytes)
        .unwrap();
        let mut corpo = Vec::new();
        let quadro = ler(&mut bytes.as_slice(), Limite::SemBloco, &mut corpo).unwrap();
        assert_eq!(
            quadro,
            Quadro::Erro {
                codigo: 1,
                mensagem: &"é".repeat(127)
            }
        );
    }
}
