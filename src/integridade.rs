pub type Hash = [u8; 32];

pub const BLOCO_MINIMO: u32 = 64 << 10;
pub const BLOCO_PADRAO: u32 = 4 << 20;
pub const BLOCO_MAXIMO: u32 = 16 << 20;
pub const BLOCOS_MAXIMO: u64 = 1 << 20;

/// Um tamanho de arquivo dividido em blocos, já dentro dos limites do protocolo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Divisao {
    tamanho: u64,
    bloco: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErroDivisao {
    BlocoInvalido,
    GrandeDemais,
}

impl Divisao {
    /// # Errors
    /// Bloco que não é potência de 2 entre 64 KiB e 16 MiB, ou arquivo com mais de 2^20 blocos.
    pub fn nova(tamanho: u64, bloco: u32) -> Result<Self, ErroDivisao> {
        if !bloco.is_power_of_two() || !(BLOCO_MINIMO..=BLOCO_MAXIMO).contains(&bloco) {
            return Err(ErroDivisao::BlocoInvalido);
        }
        if tamanho.div_ceil(u64::from(bloco)) > BLOCOS_MAXIMO {
            return Err(ErroDivisao::GrandeDemais);
        }
        Ok(Self { tamanho, bloco })
    }

    /// Divisão que o emissor usa: 4 MiB, ou a menor potência de 2 acima que caiba em 2^20 blocos.
    ///
    /// # Errors
    /// Arquivo acima de 16 TiB.
    pub fn escolher(tamanho: u64) -> Result<Self, ErroDivisao> {
        let mut bloco = BLOCO_PADRAO;
        while bloco < BLOCO_MAXIMO && tamanho.div_ceil(u64::from(bloco)) > BLOCOS_MAXIMO {
            bloco *= 2;
        }
        Self::nova(tamanho, bloco)
    }

    pub fn tamanho(&self) -> u64 {
        self.tamanho
    }

    pub fn bloco(&self) -> u32 {
        self.bloco
    }

    pub fn blocos(&self) -> u64 {
        self.tamanho.div_ceil(u64::from(self.bloco))
    }

    /// Posição e comprimento do bloco no arquivo; `None` se o índice está fora da faixa.
    pub fn trecho(&self, indice: u64) -> Option<(u64, usize)> {
        if indice >= self.blocos() {
            return None;
        }
        let posicao = indice * u64::from(self.bloco);
        Some((
            posicao,
            (self.tamanho - posicao).min(u64::from(self.bloco)) as usize,
        ))
    }
}

pub fn hash_do_bloco(dados: &[u8]) -> Hash {
    *blake3::hash(dados).as_bytes()
}

pub fn raiz<'a>(divisao: Divisao, hashes: impl IntoIterator<Item = &'a Hash>) -> Hash {
    let mut acumulador = blake3::Hasher::new();
    acumulador.update(&divisao.tamanho.to_be_bytes());
    acumulador.update(&divisao.bloco.to_be_bytes());
    for hash in hashes {
        acumulador.update(hash);
    }
    *acumulador.finalize().as_bytes()
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn bloco_cresce_ate_o_limite_de_16_tib() {
        let bloco = |tamanho| Divisao::escolher(tamanho).map(|divisao| divisao.bloco());
        assert_eq!(bloco(0), Ok(BLOCO_PADRAO));
        assert_eq!(bloco(1 << 42), Ok(BLOCO_PADRAO));
        assert_eq!(bloco((1 << 42) + 1), Ok(8 << 20));
        assert_eq!(bloco(1 << 44), Ok(BLOCO_MAXIMO));
        assert_eq!(bloco((1 << 44) + 1), Err(ErroDivisao::GrandeDemais));
        assert_eq!(bloco(u64::MAX), Err(ErroDivisao::GrandeDemais));
        assert_eq!(Divisao::nova(1, 100_000), Err(ErroDivisao::BlocoInvalido));
    }

    #[test]
    fn ultimo_bloco_pode_ser_menor() {
        let divisao = Divisao::nova(u64::from(BLOCO_MINIMO) + 1, BLOCO_MINIMO).unwrap();
        assert_eq!(divisao.trecho(0), Some((0, 65536)));
        assert_eq!(divisao.trecho(1), Some((65536, 1)));
        assert_eq!(divisao.trecho(2), None);
        assert_eq!(divisao.trecho(u64::MAX), None);
    }
}
