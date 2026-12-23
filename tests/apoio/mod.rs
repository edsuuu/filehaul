#![allow(dead_code)]

use std::fs::{self, File};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

pub const MIB: usize = 1 << 20;

pub struct Pasta(PathBuf);

impl Pasta {
    pub fn nova() -> Self {
        let raiz = if cfg!(target_os = "macos") {
            "/private/tmp"
        } else {
            "/tmp"
        };
        let saida = Command::new("mktemp")
            .args(["-d", &format!("{raiz}/filehaul-XXXXXX")])
            .output()
            .unwrap();
        assert!(saida.status.success(), "mktemp falhou");
        Self(PathBuf::from(
            String::from_utf8(saida.stdout).unwrap().trim_end(),
        ))
    }

    pub fn caminho(&self) -> &Path {
        &self.0
    }

    pub fn subpasta(&self, nome: &str) -> PathBuf {
        let caminho = self.0.join(nome);
        fs::create_dir_all(&caminho).unwrap();
        caminho
    }
}

impl Drop for Pasta {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Mesmo conteúdo para a mesma semente e o mesmo tamanho.
pub fn criar_arquivo(caminho: &Path, semente: &str, tamanho: usize) {
    let mut leitor = blake3::Hasher::new()
        .update(semente.as_bytes())
        .finalize_xof();
    let mut arquivo = File::create(caminho).unwrap();
    let mut pedaco = vec![0; MIB];
    let mut falta = tamanho;
    while falta > 0 {
        let parte = falta.min(MIB);
        leitor.fill(&mut pedaco[..parte]);
        arquivo.write_all(&pedaco[..parte]).unwrap();
        falta -= parte;
    }
}

pub fn iguais(primeiro: &Path, segundo: &Path) -> bool {
    Command::new("cmp")
        .arg("-s")
        .arg(primeiro)
        .arg(segundo)
        .status()
        .unwrap()
        .success()
}

pub fn nomes(pasta: &Path) -> Vec<String> {
    let mut nomes: Vec<String> = fs::read_dir(pasta)
        .unwrap()
        .map(|item| item.unwrap().file_name().into_string().unwrap())
        .collect();
    nomes.sort();
    nomes
}

pub fn esperar_ate(prazo: Duration, mut pronto: impl FnMut() -> bool) {
    let inicio = Instant::now();
    while !pronto() {
        assert!(inicio.elapsed() < prazo, "não aconteceu em {prazo:?}");
        thread::sleep(Duration::from_millis(5));
    }
}

pub fn matar(processo: &mut Child) {
    let _ = processo.kill();
    let _ = processo.wait();
}

/// O binário, com `FILEHAUL_HOME` dentro da pasta temporária do teste.
pub fn filehaul(casa: &Path) -> Command {
    let mut comando = Command::new(env!("CARGO_BIN_EXE_filehaul"));
    comando
        .env("FILEHAUL_HOME", casa)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    comando
}

pub fn texto(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

pub fn exigir_codigo(saida: &Output, codigo: i32) {
    assert_eq!(
        saida.status.code(),
        Some(codigo),
        "{}{}",
        texto(&saida.stdout),
        texto(&saida.stderr)
    );
}

pub struct Receptor {
    pub bilhete: String,
    pub processo: Child,
    saida: BufReader<ChildStdout>,
}

impl Receptor {
    pub fn iniciar(casa: &Path, destino: &Path, porta: u16, extras: &[&str]) -> Self {
        let mut processo = filehaul(casa)
            .arg("receber")
            .arg(destino)
            .args(["--escutar", &format!("127.0.0.1:{porta}")])
            .args(extras)
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap();
        let mut receptor = Self {
            bilhete: String::new(),
            saida: BufReader::new(processo.stdout.take().unwrap()),
            processo,
        };
        receptor.bilhete = receptor.linha();
        assert!(
            receptor.bilhete.starts_with("filehaul1://"),
            "sem bilhete: {:?}",
            receptor.bilhete
        );
        receptor
    }

    pub fn linha(&mut self) -> String {
        let mut linha = String::new();
        self.saida.read_line(&mut linha).unwrap();
        linha.trim_end().to_string()
    }
}

impl Drop for Receptor {
    fn drop(&mut self) {
        matar(&mut self.processo);
    }
}
