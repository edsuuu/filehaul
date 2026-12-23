use crate::bilhete::para_hex;
use crate::canal::aleatorio;
use crate::nome::SUFIXO_PARCIAL;
use crate::quadro::{Recusa, codigo};
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io;
use std::os::unix::fs::{FileExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

/// O arquivo de uma sessão: o parcial em recebimento ou o nome final que já existe com o tamanho ofertado.
pub struct Destino {
    arquivo: File,
    pasta: PathBuf,
    parcial: PathBuf,
    caminho_final: PathBuf,
    sobrescrever: bool,
    /// `arquivo` é o nome final, aberto só para leitura, e não o parcial, com a trava exclusiva.
    entregue: bool,
}

impl Destino {
    /// Abre o destino de um nome já validado. O parcial é criado se falta e cortado no tamanho ofertado.
    ///
    /// Entre conferir o nome final e travar o parcial, a sessão anterior pode ter concluído. Por isso o nome final é
    /// conferido de novo com a trava na mão: sem isso, o arquivo já entregue viajaria inteiro outra vez, para ser
    /// recusado no fim.
    ///
    /// # Errors
    /// Nome final que não pode ser usado, parcial preso por outra sessão, parcial que não é arquivo regular ou erro
    /// de disco.
    pub fn abrir(
        pasta: &Path,
        nome: &str,
        tamanho: u64,
        sobrescrever: bool,
    ) -> Result<Self, Recusa> {
        let caminho_final = pasta.join(nome);
        let parcial = pasta.join(format!("{nome}{SUFIXO_PARCIAL}"));
        let (arquivo, entregue) = loop {
            let no_final = tamanho_do_final(&caminho_final)?;
            let retomar_troca = sobrescrever && fs::symlink_metadata(&parcial).is_ok();
            if no_final == Some(tamanho) && !retomar_troca {
                break (abrir_final(&caminho_final)?, true);
            }
            if no_final.is_some() && !sobrescrever {
                return Err(ja_existe());
            }
            let arquivo = abrir_exclusivo(&parcial)?;
            if sobrescrever || fs::symlink_metadata(&caminho_final).is_err() {
                break (arquivo, false);
            }
            if arquivo.metadata().map_err(recusar)?.len() == 0 {
                fs::remove_file(&parcial).map_err(recusar)?;
            }
        };
        let destino = Self {
            arquivo,
            pasta: pasta.to_path_buf(),
            parcial,
            caminho_final,
            sobrescrever,
            entregue,
        };
        if !entregue && destino.tamanho()? > tamanho {
            destino.arquivo.set_len(tamanho).map_err(recusar)?;
        }
        Ok(destino)
    }

    /// # Errors
    /// Erro de disco.
    pub fn tamanho(&self) -> Result<u64, Recusa> {
        Ok(self.arquivo.metadata().map_err(recusar)?.len())
    }

    /// Bloco que chega para o arquivo já entregue quer dizer que o conteúdo é outro. Sem sobrescrita, é recusado. Com
    /// ela, o parcial vazio criado aqui faz a próxima oferta gravar nele.
    ///
    /// # Errors
    /// Arquivo já entregue, ou erro de disco, inclusive falta de espaço.
    pub fn gravar_bloco(&self, posicao: u64, dados: &[u8]) -> Result<(), Recusa> {
        if !self.entregue {
            return self.arquivo.write_all_at(dados, posicao).map_err(recusar);
        }
        if !self.sobrescrever {
            return Err(ja_existe());
        }
        abrir_exclusivo(&self.parcial)?;
        Err(Recusa::nova(
            codigo::OCUPADO,
            "o arquivo no destino tem outro conteúdo e será trocado",
        ))
    }

    /// # Errors
    /// Erro de disco, ou arquivo que acaba antes do fim do trecho.
    pub fn ler_bloco(&self, posicao: u64, dados: &mut [u8]) -> Result<(), Recusa> {
        self.arquivo.read_exact_at(dados, posicao).map_err(recusar)
    }

    /// Sincroniza e troca o parcial pelo nome final. Só substitui um arquivo quando a sobrescrita está ligada.
    ///
    /// Arquivo já entregue não muda: só sai o nome do parcial que ficou apontando para ele, quando o receptor morreu
    /// entre criar o nome final e remover o parcial.
    ///
    /// # Errors
    /// Tamanho diferente do ofertado, nome final que apareceu ou foi trocado durante o envio ou erro de disco.
    pub fn finalizar(&self, tamanho: u64) -> Result<(), Recusa> {
        if self.tamanho()? != tamanho {
            return Err(Recusa::nova(
                codigo::INTERNO,
                "o arquivo no destino mudou de tamanho durante o envio",
            ));
        }
        self.arquivo.sync_all().map_err(recusar)?;
        if self.entregue {
            if !aponta_para(&self.caminho_final, &self.arquivo)? {
                return Err(ocupado());
            }
            if aponta_para(&self.parcial, &self.arquivo)? {
                fs::remove_file(&self.parcial).map_err(recusar)?;
            }
        } else if self.sobrescrever {
            tamanho_do_final(&self.caminho_final)?;
            fs::rename(&self.parcial, &self.caminho_final).map_err(recusar)?;
        } else {
            fs::hard_link(&self.parcial, &self.caminho_final).map_err(recusar)?;
            fs::remove_file(&self.parcial).map_err(recusar)?;
        }
        File::open(&self.pasta)
            .and_then(|pasta| pasta.sync_all())
            .map_err(recusar)
    }
}

/// Confere que a pasta aceita criar arquivo e hard link, de que o nome final sem sobrescrita depende.
///
/// # Errors
/// Pasta sem permissão de escrita ou volume sem hard link, com a saída para cada caso.
pub fn conferir_hard_link(pasta: &Path) -> io::Result<()> {
    let sorteado = para_hex(&aleatorio::<8>()?);
    let [primeiro, segundo] =
        ["a", "b"].map(|parte| pasta.join(format!(".filehaul-teste-{sorteado}{parte}")));
    let explicar = |motivo: &str, erro: io::Error| {
        io::Error::new(
            erro.kind(),
            format!("{} {motivo} ({erro})", pasta.display()),
        )
    };
    File::create_new(&primeiro).map_err(|erro| explicar("não aceita criar arquivo", erro))?;
    let ligado = fs::hard_link(&primeiro, &segundo);
    let limpo = fs::remove_file(&primeiro);
    ligado.map_err(|erro| {
        explicar(
            "não aceita hard link, e sem ele não dá para garantir que nada é sobrescrito. \
             Escolha uma pasta em outro volume, ou use --sobrescrever para aceitar que um \
             arquivo de mesmo nome seja trocado",
            erro,
        )
    })?;
    fs::remove_file(&segundo).and(limpo)
}

/// `None` se o nome está livre. O que não é arquivo regular nunca é trocado nem conferido.
fn tamanho_do_final(caminho: &Path) -> Result<Option<u64>, Recusa> {
    match fs::symlink_metadata(caminho) {
        Ok(dados) if dados.is_file() => Ok(Some(dados.len())),
        Ok(_) => Err(ja_existe()),
        Err(erro) if erro.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(erro) => Err(recusar(erro)),
    }
}

fn abrir_final(caminho: &Path) -> Result<File, Recusa> {
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(caminho)
        .map_err(recusar)
}

fn aponta_para(caminho: &Path, arquivo: &File) -> Result<bool, Recusa> {
    let dados = arquivo.metadata().map_err(recusar)?;
    Ok(fs::symlink_metadata(caminho)
        .is_ok_and(|atual| (atual.dev(), atual.ino()) == (dados.dev(), dados.ino())))
}

/// Abre ou cria o parcial, com a trava na mão e sem outro nome no disco.
///
/// Entre abrir e travar, a sessão anterior pode ter concluído, e o arquivo aberto já seria o entregue. Por isso o
/// caminho é conferido de novo depois da trava. Parcial com outro nome no disco (hard link) nunca é gravado: só o
/// nome dele sai, e a volta seguinte cria outro.
fn abrir_exclusivo(caminho: &Path) -> Result<File, Recusa> {
    loop {
        let arquivo = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .custom_flags(libc::O_NOFOLLOW)
            .open(caminho)
            .map_err(|erro| match fs::symlink_metadata(caminho) {
                Ok(dados) if !dados.is_file() => parcial_incomum(),
                _ => recusar(erro),
            })?;
        if !arquivo.metadata().map_err(recusar)?.is_file() {
            return Err(parcial_incomum());
        }
        arquivo.try_lock().map_err(|erro| match erro {
            TryLockError::WouldBlock => ocupado(),
            TryLockError::Error(erro) => recusar(erro),
        })?;
        if !aponta_para(caminho, &arquivo)? {
            return Err(ocupado());
        }
        if arquivo.metadata().map_err(recusar)?.nlink() == 1 {
            return Ok(arquivo);
        }
        fs::remove_file(caminho).map_err(recusar)?;
    }
}

fn parcial_incomum() -> Recusa {
    Recusa::nova(
        codigo::INTERNO,
        "o parcial no destino não é um arquivo comum",
    )
}

fn ja_existe() -> Recusa {
    Recusa::nova(
        codigo::JA_EXISTE,
        "já existe outro arquivo com esse nome no destino",
    )
}

fn ocupado() -> Recusa {
    Recusa::nova(
        codigo::OCUPADO,
        "o destino ainda segura a sessão anterior deste arquivo",
    )
}

fn recusar(erro: io::Error) -> Recusa {
    match erro.kind() {
        io::ErrorKind::AlreadyExists => ja_existe(),
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => {
            Recusa::nova(codigo::SEM_ESPACO, "acabou o espaço no destino")
        }
        _ => Recusa::nova(codigo::INTERNO, format!("erro de disco no destino: {erro}")),
    }
}
