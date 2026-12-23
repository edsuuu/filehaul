use crate::destino::Destino;
use crate::integridade::{Divisao, Hash, hash_do_bloco, raiz};
use crate::quadro::{Falha, HASHES_POR_TENHO, Recusa, codigo};
use std::io;
use std::panic;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

/// Com 8, a releitura foi de 1,2 a 1,5 vez mais rápida, tomando todos os núcleos da máquina de quem recebe.
const LEITORES_MAXIMO: usize = 4;
/// Lido por vez na releitura, para a memória não crescer com o tamanho do bloco.
const PEDACO: usize = 1 << 20;
/// De quanto em quanto tempo quem espera confere se ainda vale a pena.
pub const VIGIA: Duration = Duration::from_millis(200);

/// Uma transferência em andamento no receptor, dividida entre a conexão principal e as extras.
pub struct Sessao {
    divisao: Divisao,
    destino: Destino,
    estado: Mutex<Estado>,
    mudou: Condvar,
}

struct Estado {
    /// Bloco em gravação fica sem hash: a conclusão espera por ele.
    hashes: Vec<Option<Hash>>,
    faltam: u64,
    /// Índices que já vieram pela rede. Duas gravações do mesmo bloco deixariam no disco outra coisa que não o hash.
    recebidos: Vec<bool>,
    enviados: u64,
    extras: usize,
    teve_extra: bool,
    encerrada: bool,
    /// O que encerrou a sessão numa extra, para a principal responder.
    falha: Option<Falha>,
}

impl Sessao {
    /// Relê o que o destino já tem e calcula o hash de cada bloco que está inteiro nele.
    ///
    /// `desistir` interrompe a releitura entre um bloco e outro; o que ela devolve depois disso não serve.
    ///
    /// # Errors
    /// Erro de disco.
    pub fn retomar(
        divisao: Divisao,
        destino: Destino,
        atraso_teste: Duration,
        desistir: &AtomicBool,
    ) -> Result<Self, Recusa> {
        let hashes = reler(divisao, &destino, atraso_teste, desistir)?;
        let estado = Estado {
            faltam: hashes.iter().filter(|hash| hash.is_none()).count() as u64,
            recebidos: vec![false; hashes.len()],
            hashes,
            enviados: 0,
            extras: 0,
            teve_extra: false,
            encerrada: false,
            falha: None,
        };
        Ok(Self {
            divisao,
            destino,
            estado: Mutex::new(estado),
            mudou: Condvar::new(),
        })
    }

    pub fn divisao(&self) -> Divisao {
        self.divisao
    }

    pub fn blocos_tenho(&self) -> u64 {
        self.divisao.blocos() - self.travar().faltam
    }

    /// Um grupo dos hashes relidos do disco, do tamanho de um `TENHO`. Bloco que uma extra apressada já está trocando
    /// vai com hash zerado.
    pub fn declarados(&self, primeiro: u64, blocos_tenho: u64) -> Vec<Hash> {
        let fim = blocos_tenho.min(primeiro + HASHES_POR_TENHO as u64);
        self.travar().hashes[primeiro as usize..fim as usize]
            .iter()
            .map(|hash| hash.unwrap_or_default())
            .collect()
    }

    /// Bytes que chegaram pela rede e foram gravados.
    pub fn enviados(&self) -> u64 {
        self.travar().enviados
    }

    /// Conta mais uma conexão até o valor devolvido ser largado. `None` se a sessão acabou.
    pub fn entrar(self: &Arc<Self>) -> Option<Extra> {
        let mut estado = self.travar();
        if estado.encerrada {
            return None;
        }
        estado.extras += 1;
        estado.teve_extra = true;
        Some(Extra(Arc::clone(self)))
    }

    /// Depois disto nenhuma gravação começa, e as conexões da sessão se fecham.
    pub fn encerrar(&self, falha: Option<Falha>) {
        let mut estado = self.travar();
        estado.encerrada = true;
        if estado.falha.is_none() {
            estado.falha = falha;
        }
        self.mudou.notify_all();
    }

    pub fn encerrada(&self) -> bool {
        self.travar().encerrada
    }

    pub fn tirar_falha(&self) -> Option<Falha> {
        self.travar().falha.take()
    }

    /// Confere índice, tamanho e hash antes de gravar.
    ///
    /// # Errors
    /// Bloco que não confere, sessão que já acabou ou erro de disco.
    pub fn receber_bloco(&self, indice: u64, hash: Hash, dados: &[u8]) -> Result<(), Falha> {
        let recusar = |motivo: &str| Err(Recusa::nova(codigo::BLOCO_INVALIDO, motivo).into());
        let Some((posicao, comprimento)) = self.divisao.trecho(indice) else {
            return recusar("bloco com índice fora da faixa");
        };
        if dados.len() != comprimento || hash_do_bloco(dados) != hash {
            return recusar("bloco com tamanho ou hash errado");
        }
        let indice = indice as usize;
        {
            let mut estado = self.travar();
            if estado.encerrada {
                return Err(acabou().into());
            }
            if estado.recebidos[indice] {
                return recusar("bloco repetido na mesma sessão");
            }
            estado.recebidos[indice] = true;
            if estado.hashes[indice].take().is_some() {
                estado.faltam += 1;
            }
        }
        self.destino.gravar_bloco(posicao, dados)?;
        let mut estado = self.travar();
        estado.hashes[indice] = Some(hash);
        estado.faltam -= 1;
        estado.enviados += dados.len() as u64;
        Ok(())
    }

    /// Espera as extras fecharem, compara a raiz e cria o nome final.
    ///
    /// Ter hash de todos os blocos não basta para deixar de esperar: um deles pode ser o do parcial estragado, com o
    /// bloco certo ainda a caminho por uma extra.
    ///
    /// # Errors
    /// Bloco faltando, sessão encerrada por uma extra ou por `desistir`, raiz diferente ou erro ao finalizar o arquivo.
    pub fn concluir(&self, esperada: Hash, desistir: &AtomicBool) -> Result<(), Falha> {
        let mut estado = self.travar();
        while estado.extras > 0 && !estado.encerrada && !desistir.load(Ordering::Relaxed) {
            estado = self
                .mudou
                .wait_timeout(estado, VIGIA)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        if estado.encerrada {
            return Err(acabou().into());
        }
        // Daqui em diante nenhuma extra grava, e com `faltam` em zero nenhuma está gravando.
        estado.encerrada = true;
        let falha = if estado.faltam > 0 {
            Recusa::nova(codigo::INCOMPLETO, "faltam blocos no destino")
        } else if raiz(self.divisao, estado.hashes.iter().flatten()) != esperada {
            Recusa::nova(codigo::RAIZ_DIFERENTE, "a raiz de integridade não confere")
        } else {
            drop(estado);
            return Ok(self.destino.finalizar(self.divisao.tamanho())?);
        };
        if estado.teve_extra {
            let mensagem = "uma conexão caiu e levou blocos com ela";
            return Err(Recusa::nova(codigo::OCUPADO, mensagem).into());
        }
        Err(falha.into())
    }

    fn travar(&self) -> MutexGuard<'_, Estado> {
        self.estado.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A vaga de uma conexão extra na sessão.
pub struct Extra(Arc<Sessao>);

impl Extra {
    pub fn sessao(&self) -> &Sessao {
        &self.0
    }
}

impl Drop for Extra {
    fn drop(&mut self) {
        self.0.travar().extras -= 1;
        self.0.mudou.notify_all();
    }
}

/// O erro de quem tentou usar uma sessão que já acabou.
pub fn acabou() -> io::Error {
    io::Error::new(io::ErrorKind::ConnectionAborted, "a sessão acabou")
}

/// Hash de cada bloco do arquivo; `None` no que o disco não tem por inteiro.
fn reler(
    divisao: Divisao,
    destino: &Destino,
    atraso_teste: Duration,
    desistir: &AtomicBool,
) -> Result<Vec<Option<Hash>>, Recusa> {
    let no_disco = destino.tamanho()?;
    let mut hashes = vec![None; divisao.blocos() as usize];
    let proximo = AtomicU64::new(0);
    let ler_blocos = || -> Result<Vec<(u64, Hash)>, Recusa> {
        let mut lidos = Vec::new();
        let mut pedaco = vec![0; PEDACO.min(divisao.bloco() as usize)];
        while !desistir.load(Ordering::Relaxed) {
            let indice = proximo.fetch_add(1, Ordering::Relaxed);
            let Some((posicao, comprimento)) = divisao.trecho(indice) else {
                break;
            };
            let fim = posicao + comprimento as u64;
            if fim > no_disco {
                break;
            }
            thread::sleep(atraso_teste);
            let mut hash = blake3::Hasher::new();
            for inicio in (posicao..fim).step_by(pedaco.len()) {
                let quantos = pedaco.len().min((fim - inicio) as usize);
                destino.ler_bloco(inicio, &mut pedaco[..quantos])?;
                hash.update(&pedaco[..quantos]);
            }
            lidos.push((indice, *hash.finalize().as_bytes()));
        }
        Ok(lidos)
    };
    let leitores = thread::available_parallelism()
        .map_or(1, usize::from)
        .min(LEITORES_MAXIMO)
        .min(no_disco.div_ceil(u64::from(divisao.bloco())) as usize);
    thread::scope(|escopo| {
        let tarefas: Vec<_> = (0..leitores).map(|_| escopo.spawn(ler_blocos)).collect();
        for tarefa in tarefas {
            let lidos = tarefa
                .join()
                .unwrap_or_else(|panico| panic::resume_unwind(panico));
            for (indice, hash) in lidos? {
                hashes[indice as usize] = Some(hash);
            }
        }
        Ok(hashes)
    })
}
