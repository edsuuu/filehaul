pub mod bilhete;
pub mod canal;
pub mod destino;
pub mod emissor;
pub mod integridade;
pub mod nome;
pub mod quadro;
pub mod receptor;
pub mod sessao;

use integridade::Hash;
use std::fmt;
use std::time::Duration;

/// Resultado de uma transferência, igual nas duas pontas. O `Display` é a linha `concluido`.
#[derive(Debug, Clone)]
pub struct Resumo {
    pub nome: String,
    pub bytes: u64,
    pub enviados: u64,
    pub duracao: Duration,
    pub raiz: Hash,
}

impl fmt::Display for Resumo {
    fn fmt(&self, saida: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            saida,
            "concluido nome={} bytes={} enviados={} reaproveitados={} segundos={:.3} raiz={}",
            nome::limpar(&self.nome),
            self.bytes,
            self.enviados,
            self.bytes.saturating_sub(self.enviados),
            self.duracao.as_secs_f64(),
            bilhete::para_hex(&self.raiz),
        )
    }
}
