mod apoio;

use apoio::{
    MIB, Pasta, Receptor, criar_arquivo, esperar_ate, exigir_codigo, filehaul, iguais, matar,
    nomes, texto,
};
use std::fs;
use std::io::Write;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

const PORTA: u16 = 4565;

static UM_POR_VEZ: Mutex<()> = Mutex::new(());

struct Cena {
    _pasta: Pasta,
    casa: PathBuf,
    origem: PathBuf,
    destino: PathBuf,
    _porta: MutexGuard<'static, ()>,
}

impl Cena {
    fn nova() -> Self {
        let porta = UM_POR_VEZ.lock().unwrap_or_else(PoisonError::into_inner);
        let pasta = Pasta::nova();
        Self {
            casa: pasta.subpasta("casa"),
            origem: pasta.subpasta("origem"),
            destino: pasta.subpasta("destino"),
            _pasta: pasta,
            _porta: porta,
        }
    }

    fn receptor(&self) -> Receptor {
        Receptor::iniciar(&self.casa, &self.destino, PORTA, &[])
    }

    fn criar(&self, nome: &str, tamanho: usize) -> PathBuf {
        let caminho = self.origem.join(nome);
        criar_arquivo(&caminho, nome, tamanho);
        caminho
    }

    fn rodar(&self, argumentos: &[&str]) -> Output {
        filehaul(&self.casa).args(argumentos).output().unwrap()
    }
}

fn caminho(arquivo: &Path) -> &str {
    arquivo.to_str().unwrap()
}

fn campo<'a>(linha: &'a str, nome: &str) -> &'a str {
    linha
        .split(' ')
        .find_map(|parte| parte.strip_prefix(nome)?.strip_prefix('='))
        .unwrap_or_else(|| panic!("sem {nome}: {linha:?}"))
}

/// O que muda quando alguém troca ou regrava o arquivo.
fn marca(arquivo: &Path) -> (u64, i64, i64) {
    let dados = fs::metadata(arquivo).unwrap();
    (dados.ino(), dados.mtime(), dados.mtime_nsec())
}

fn sem_controle(saida: &Output) {
    for bytes in [&saida.stdout, &saida.stderr] {
        assert!(
            !bytes.contains(&b'\r') && !bytes.contains(&0x1b),
            "sequência de controle fora de terminal: {:?}",
            texto(bytes)
        );
    }
}

/// Erro de uso ou local: código, mensagem em português e nada no stdout.
fn exigir_erro(saida: &Output, codigo: i32, trechos: &[&str]) {
    exigir_codigo(saida, codigo);
    sem_controle(saida);
    assert!(saida.stdout.is_empty(), "{}", texto(&saida.stdout));
    let erro = texto(&saida.stderr);
    for trecho in trechos {
        assert!(erro.contains(trecho), "falta {trecho:?} em {erro:?}");
    }
}

#[test]
fn ajuda_em_portugues_para_cada_comando() {
    let cena = Cena::nova();
    let casos: [(&[&str], &[&str]); 5] = [
        (
            &["--help"],
            &["filehaul receber", "filehaul enviar", "filehaul raiz"],
        ),
        (
            &["ajuda"],
            &["filehaul receber", "filehaul enviar", "filehaul raiz"],
        ),
        (
            &["receber", "--help"],
            &["--escutar", "--sobrescrever", "Ctrl-C"],
        ),
        (
            &["enviar", "-h"],
            &["--conexoes", "--espera", "entrada padrão"],
        ),
        (&["raiz", "--ajuda"], &["filehaul raiz ARQUIVO"]),
    ];
    for (argumentos, trechos) in casos {
        let saida = cena.rodar(argumentos);
        exigir_codigo(&saida, 0);
        sem_controle(&saida);
        let ajuda = texto(&saida.stdout);
        for trecho in trechos {
            assert!(
                ajuda.contains(trecho),
                "{argumentos:?} sem {trecho:?}: {ajuda}"
            );
        }
    }
    assert!(!cena.casa.join("identidade").exists());
}

#[test]
fn erro_de_uso_sai_com_1_em_portugues() {
    let cena = Cena::nova();
    let arquivo = cena.criar("a.bin", 10);
    let arquivo = caminho(&arquivo);
    let pasta = caminho(&cena.origem);
    let segredo = "filehaul1://segredo";
    let casos: [(&[&str], &str); 14] = [
        (&[], "falta o comando"),
        (&[segredo], "comando desconhecido"),
        (&["receber"], "falta a pasta"),
        (&["receber", pasta, segredo], "argumento a mais"),
        (&["receber", "nao-existe"], "crie a pasta"),
        (&["receber", pasta, "--escutar", "x"], "IP:PORTA"),
        (&["enviar"], "falta o bilhete"),
        (&["enviar", segredo], "falta o arquivo"),
        (&["enviar", segredo, arquivo], "bilhete inválido"),
        (
            &["enviar", segredo, arquivo, "--nao-existe"],
            "opção desconhecida",
        ),
        (&["enviar", segredo, arquivo, "--espera"], "falta o valor"),
        (
            &["enviar", segredo, arquivo, "--conexoes", "x"],
            "número inteiro",
        ),
        (
            &["enviar", segredo, arquivo, arquivo, "--nome", "b"],
            "um arquivo só",
        ),
        (&["raiz"], "falta o arquivo"),
    ];
    for (argumentos, trecho) in casos {
        let saida = cena.rodar(argumentos);
        exigir_erro(&saida, 1, &["erro: ", trecho]);
        assert!(!texto(&saida.stderr).contains("segredo/"), "{argumentos:?}");
        if !trecho.contains("bilhete") {
            assert!(!texto(&saida.stderr).contains(segredo), "{argumentos:?}");
        }
    }
    exigir_erro(
        &cena.rodar(&["raiz", "nao-existe"]),
        1,
        &["confira o caminho"],
    );
    exigir_erro(&cena.rodar(&["raiz", pasta]), 1, &["tar"]);
    exigir_erro(&cena.rodar(&["raiz", "a\u{1b}[31m"]), 1, &["a\u{fffd}[31m"]);
}

#[test]
fn concluido_e_raiz_iguais_nas_tres_fontes() {
    let cena = Cena::nova();
    let origem = cena.criar("video.bin", 9 * MIB);
    let mut receptor = cena.receptor();

    let saida = cena.rodar(&["enviar", &receptor.bilhete, caminho(&origem)]);
    exigir_codigo(&saida, 0);
    sem_controle(&saida);
    let linha = texto(&saida.stdout);
    let linha = linha.strip_suffix('\n').unwrap();
    let chaves: Vec<_> = linha
        .split(' ')
        .map(|parte| parte.split('=').next().unwrap())
        .collect();
    assert_eq!(
        chaves,
        [
            "concluido",
            "nome",
            "bytes",
            "enviados",
            "reaproveitados",
            "segundos",
            "raiz"
        ]
    );
    assert_eq!(campo(linha, "nome"), "video.bin");
    assert_eq!(campo(linha, "bytes"), (9 * MIB).to_string());
    assert_eq!(campo(linha, "enviados"), (9 * MIB).to_string());
    assert_eq!(campo(linha, "reaproveitados"), "0");

    let recebido = cena.destino.join("video.bin");
    let raiz = cena.rodar(&["raiz", caminho(&recebido)]);
    exigir_codigo(&raiz, 0);
    sem_controle(&raiz);
    let raiz = texto(&raiz.stdout);
    assert_eq!(raiz.trim_end(), campo(linha, "raiz"));
    let recebida = receptor.linha();
    // Cada lado mede o próprio tempo; o resto da linha é igual.
    let recebida = recebida.replace(campo(&recebida, "segundos"), campo(linha, "segundos"));
    assert_eq!(recebida, linha);
}

#[test]
fn recusa_sai_com_3_e_rede_com_2() {
    let cena = Cena::nova();
    let origem = cena.criar("a.bin", MIB);
    fs::write(cena.destino.join("a.bin"), "outro").unwrap();
    let receptor = cena.receptor();
    let bilhete = receptor.bilhete.clone();

    let saida = cena.rodar(&["enviar", &bilhete, caminho(&origem)]);
    exigir_erro(&saida, 3, &["já existe", "--nome"]);

    drop(receptor);
    let saida = cena.rodar(&["enviar", &bilhete, caminho(&origem), "--espera", "0"]);
    exigir_erro(&saida, 2, &["ninguém está recebendo", "filehaul receber"]);
}

#[test]
fn varios_arquivos_param_no_primeiro_erro() {
    let cena = Cena::nova();
    let (a, c) = (cena.criar("a.bin", MIB), cena.criar("c.bin", MIB));
    let receptor = cena.receptor();
    let falta = cena.origem.join("b.bin");

    let saida = cena.rodar(&[
        "enviar",
        &receptor.bilhete,
        caminho(&a),
        caminho(&falta),
        caminho(&c),
    ]);

    exigir_codigo(&saida, 1);
    sem_controle(&saida);
    assert_eq!(texto(&saida.stdout).lines().count(), 1);
    let erro = texto(&saida.stderr);
    assert!(
        erro.contains("falhou em") && erro.contains("b.bin"),
        "{erro}"
    );
    let nao_tentados = erro
        .lines()
        .find(|linha| linha.starts_with("não tentados:"))
        .unwrap_or_else(|| panic!("{erro}"));
    assert!(nao_tentados.contains("c.bin"), "{erro}");
    assert_eq!(nomes(&cena.destino), ["a.bin"]);
}

#[test]
fn dois_arquivos_com_o_mesmo_nome_sao_erro_de_uso() {
    let cena = Cena::nova();
    for pasta in ["x", "y", "z"] {
        fs::create_dir(cena.origem.join(pasta)).unwrap();
    }
    let primeiro = cena.criar("x/v.bin", MIB);
    let receptor = Receptor::iniciar(&cena.casa, &cena.destino, PORTA, &["--sobrescrever"]);

    let acentuado = cena.criar("x/r\u{e9}.bin", MIB);
    let pares = [
        (&primeiro, "y/v.bin"),
        (&primeiro, "z/V.BIN"),
        // O mesmo "é", decomposto: para o APFS é o mesmo nome.
        (&acentuado, "y/re\u{301}.bin"),
    ];
    for (primeiro, outro) in pares {
        let outro = cena.criar(outro, MIB);
        let saida = cena.rodar(&[
            "enviar",
            &receptor.bilhete,
            caminho(primeiro),
            caminho(&outro),
        ]);

        exigir_erro(&saida, 1, &[caminho(primeiro), caminho(&outro), "--nome"]);
        assert!(nomes(&cena.destino).is_empty());
    }
}

#[test]
fn repetir_tres_arquivos_depois_de_matar_no_terceiro() {
    let cena = Cena::nova();
    let arquivos = [
        cena.criar("a.bin", 8 * MIB),
        cena.criar("b.bin", 8 * MIB),
        cena.criar("c.bin", 96 * MIB),
    ];
    let receptor = cena.receptor();
    let enviar = |extras: &[&str]| {
        let mut comando = filehaul(&cena.casa);
        comando
            .args(["enviar", &receptor.bilhete])
            .args(&arquivos)
            .args(extras);
        comando
    };

    let mut emissor = enviar(&["--limite", "32M", "--espera", "0"])
        .spawn()
        .unwrap();
    let parcial = cena.destino.join("c.bin.filehaul-parcial");
    esperar_ate(Duration::from_secs(30), || {
        fs::metadata(&parcial).is_ok_and(|dados| dados.len() >= 32 * MIB as u64)
    });
    matar(&mut emissor);
    assert_eq!(
        nomes(&cena.destino),
        ["a.bin", "b.bin", "c.bin.filehaul-parcial"]
    );
    let prontos = [cena.destino.join("a.bin"), cena.destino.join("b.bin")];
    let antes = prontos.each_ref().map(|arquivo| marca(arquivo));

    let saida = enviar(&[]).output().unwrap();

    exigir_codigo(&saida, 0);
    sem_controle(&saida);
    let linhas = texto(&saida.stdout);
    println!("{linhas}");
    let linhas: Vec<_> = linhas.lines().collect();
    assert_eq!(linhas.len(), 3);
    assert_eq!(campo(linhas[0], "enviados"), "0");
    assert_eq!(campo(linhas[1], "enviados"), "0");
    assert_ne!(campo(linhas[2], "reaproveitados"), "0");
    assert_eq!(prontos.each_ref().map(|arquivo| marca(arquivo)), antes);
    for arquivo in &arquivos {
        assert!(iguais(
            arquivo,
            &cena.destino.join(arquivo.file_name().unwrap())
        ));
    }
}

/// Roda o binário num terminal, pelo `script` do sistema, e devolve tudo que apareceu na tela.
fn rodar_em_terminal(casa: &Path, argumentos: &[&str]) -> String {
    let binario = env!("CARGO_BIN_EXE_filehaul");
    let mut comando = Command::new("script");
    if cfg!(target_os = "macos") {
        comando.args(["-q", "/dev/null", binario]).args(argumentos);
    } else {
        let linha = format!("'{binario}' '{}'", argumentos.join("' '"));
        comando.args(["-qec", &linha, "/dev/null"]);
    }
    let saida = comando
        .env("FILEHAUL_HOME", casa)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    exigir_codigo(&saida, 0);
    texto(&saida.stdout)
}

/// Bytes por segundo da linha de progresso, quando ela mostra a vazão.
fn vazao(linha: &str) -> Option<f64> {
    let (valor, unidade) = linha
        .split("  ")
        .find_map(|parte| parte.trim().strip_suffix("/s"))?
        .split_once(' ')?;
    let potencia = ["B", "KiB", "MiB", "GiB"]
        .iter()
        .position(|conhecida| *conhecida == unidade)?;
    Some(valor.parse::<f64>().unwrap() * 1024_f64.powi(potencia as i32))
}

#[test]
fn vazao_da_retomada_nao_passa_do_limite() {
    let cena = Cena::nova();
    let origem = cena.criar("video.bin", 128 * MIB);
    let receptor = cena.receptor();
    let limite = 32 * MIB;
    let argumentos = [
        "enviar",
        &receptor.bilhete,
        caminho(&origem),
        "--limite",
        "32M",
    ];
    let mut emissor = filehaul(&cena.casa).args(argumentos).spawn().unwrap();
    let parcial = cena.destino.join("video.bin.filehaul-parcial");
    esperar_ate(Duration::from_secs(30), || {
        fs::metadata(&parcial).is_ok_and(|dados| dados.len() >= 64 * MIB as u64)
    });
    matar(&mut emissor);

    let tela = rodar_em_terminal(&cena.casa, &argumentos);

    println!("{}", tela.replace('\r', "\n"));
    assert_ne!(campo(tela.trim_end(), "reaproveitados"), "0");
    let vazoes: Vec<_> = tela.split('\r').filter_map(vazao).collect();
    assert!(vazoes.len() >= 3, "poucas medidas: {vazoes:?}");
    // 5% de folga: o relógio da tela começa até uma escrita depois do primeiro bloco.
    let teto = limite as f64 * 1.05;
    assert!(vazoes.iter().all(|vazao| *vazao <= teto), "{vazoes:?}");
}

#[test]
fn bilhete_pela_entrada_padrao_nao_aparece_no_ps() {
    let cena = Cena::nova();
    let origem = cena.criar("video.bin", 32 * MIB);
    let receptor = cena.receptor();

    let mut emissor = filehaul(&cena.casa)
        .args(["enviar", "-", caminho(&origem), "--limite", "32M"])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    writeln!(emissor.stdin.take().unwrap(), "{}", receptor.bilhete).unwrap();
    esperar_ate(Duration::from_secs(30), || !nomes(&cena.destino).is_empty());
    let ps = Command::new("ps")
        .args(["-o", "args=", "-p", &emissor.id().to_string()])
        .output()
        .unwrap();
    let saida = emissor.wait_with_output().unwrap();

    let argumentos = texto(&ps.stdout);
    assert!(argumentos.contains("enviar -"), "{argumentos}");
    let segredo = receptor.bilhete.rsplit('/').next().unwrap();
    assert!(!argumentos.contains("filehaul1://") && !argumentos.contains(segredo));
    exigir_codigo(&saida, 0);
    sem_controle(&saida);
    assert!(iguais(&origem, &cena.destino.join("video.bin")));
}
