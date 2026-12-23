use filehaul::Resumo;
use filehaul::bilhete::{self, Bilhete};
use filehaul::canal::Identidade;
use filehaul::emissor::{self, Erro};
use filehaul::integridade::{self, Divisao, hash_do_bloco};
use filehaul::nome::limpar;
use filehaul::quadro::codigo;
use filehaul::receptor::{self, Receptor};
use lexopt::prelude::*;
use std::collections::HashMap;
use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io::{self, IsTerminal, Write};
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};
use unicode_normalization::UnicodeNormalization;

/// Largura em que a linha de progresso cabe, e que apaga a anterior sem sequência de controle além do `\r`.
const LARGURA: usize = 78;
/// Entre uma tentativa e outra o contador para, e redesenhar mostraria uma vazão que não existe.
static ENTRE_TENTATIVAS: AtomicBool = AtomicBool::new(false);

const USO: &str = "\
filehaul envia um arquivo grande de uma máquina para outra, cifrado, conferido e com retomada.

Uso:
  filehaul receber DIR [--escutar IP:PORTA] [--anunciar HOST[:PORTA]] [--novo-bilhete]
                       [--sobrescrever] [--max-tamanho N]
  filehaul enviar BILHETE|- ARQUIVO... [--conexoes N] [--limite TAXA] [--nome NOME] [--espera SEGUNDOS]
  filehaul raiz ARQUIVO

filehaul COMANDO --help explica cada um.";

const AJUDA_RECEBER: &str = "\
Uso: filehaul receber DIR [opções]

Mostra um bilhete e fica no ar, gravando em DIR um envio depois do outro, até Ctrl-C.
O bilhete é um segredo: quem o tem grava arquivos novos em DIR.

  --escutar IP:PORTA        onde escutar (padrão 0.0.0.0:4210)
  --anunciar HOST[:PORTA]   endereço que vai no bilhete, para porta redirecionada ou nome de DNS
  --novo-bilhete            troca o bilhete; o anterior deixa de valer
  --sobrescrever            troca arquivo de mesmo nome; obrigatório em FAT e exFAT
  --max-tamanho N           recusa arquivo maior que N (aceita K, M, G e T, múltiplos de 1024)

A identidade fica em ~/.config/filehaul; a variável FILEHAUL_HOME troca a pasta.
Sai com 1 quando não consegue começar.";

const AJUDA_ENVIAR: &str = "\
Uso: filehaul enviar BILHETE|- ARQUIVO... [opções]

Envia um arquivo por vez, na ordem dada, e para no primeiro que falhar.
Repetir o mesmo comando continua de onde parou.
Com - no lugar do bilhete, ele é lido da primeira linha da entrada padrão e não aparece no ps.

  --conexoes N       conexões em paralelo, de 1 a 16 (padrão 4)
  --limite TAXA      teto de bytes por segundo, como 500K ou 50M
  --nome NOME        nome no destino; só com um arquivo
  --espera SEGUNDOS  quanto insistir sem progresso antes de desistir (padrão 300; 0 tenta uma vez)

Códigos de saída: 0 concluído; 1 erro de uso ou local; 2 a rede desistiu (repita para continuar);
3 o destino recusou.";

const AJUDA_RAIZ: &str = "\
Uso: filehaul raiz ARQUIVO

Lê o arquivo do disco e mostra a raiz de integridade dele, a mesma da linha concluido.";

fn main() -> ExitCode {
    let Err(erro) = executar(lexopt::Parser::from_env()) else {
        return ExitCode::SUCCESS;
    };
    if let Some(uso) = erro.downcast_ref::<lexopt::Error>() {
        avisar(&format!("erro: {}\n\n{USO}", limpar(&descrever_uso(uso))));
        return ExitCode::FAILURE;
    }
    avisar(&format!("erro: {}", limpar(&erro.to_string())));
    let erro = erro.downcast_ref::<Erro>();
    if let Some(saida) = erro.and_then(o_que_fazer) {
        avisar(saida);
    }
    match erro {
        Some(Erro::Rede(_)) => ExitCode::from(2),
        Some(Erro::Recusado(_)) => ExitCode::from(3),
        _ => ExitCode::FAILURE,
    }
}

/// Stderr fechado não derruba o programa nem troca o código de saída.
fn avisar(mensagem: &str) {
    let _ = writeln!(io::stderr(), "{mensagem}");
}

fn descrever_uso(erro: &lexopt::Error) -> String {
    match erro {
        lexopt::Error::MissingValue {
            option: Some(opcao),
        } => format!("falta o valor de {opcao}"),
        lexopt::Error::MissingValue { option: None } => "falta um valor".to_string(),
        lexopt::Error::UnexpectedOption(opcao) => format!("opção desconhecida: {opcao}"),
        // O valor não é repetido: pode ser o bilhete fora do lugar.
        lexopt::Error::UnexpectedArgument(_) => "argumento a mais".to_string(),
        lexopt::Error::UnexpectedValue { option, .. } => format!("{option} não aceita valor"),
        lexopt::Error::ParsingFailed { value, error } => {
            format!("valor inválido {value:?}: {error}")
        }
        lexopt::Error::NonUnicodeValue(_) => "o valor não é texto UTF-8".to_string(),
        lexopt::Error::Custom(motivo) => motivo.to_string(),
    }
}

/// A saída para os erros cuja mensagem só diz o que houve.
fn o_que_fazer(erro: &Erro) -> Option<&'static str> {
    let recusa = match erro {
        Erro::Rede(_) => return Some("Confira se o filehaul receber continua no ar no destino."),
        Erro::Recusado(recusa) => recusa,
        Erro::Local(_) | Erro::OrigemMudou(_) => return None,
    };
    Some(match recusa.codigo {
        codigo::NAO_AUTORIZADO => "Copie o bilhete que o filehaul receber mostra agora no destino.",
        codigo::NOME_INVALIDO => "Escolha outro nome com --nome.",
        codigo::JA_EXISTE => {
            "Envie com --nome, tire o arquivo do destino ou rode o receber com --sobrescrever."
        }
        codigo::OCUPADO => "Espere o outro envio acabar e repita o comando.",
        codigo::GRANDE_DEMAIS => "Aumente o --max-tamanho do receber ou divida o arquivo.",
        codigo::SEM_ESPACO => {
            "Libere espaço no destino e repita o comando; o que já chegou é reaproveitado."
        }
        codigo::INTERNO => "Resolva o problema de disco no destino e repita o comando.",
        _ => "Confira se as duas pontas usam a mesma versão do filehaul e repita o comando.",
    })
}

/// Comando desconhecido não repete o valor: quem esquece o `enviar` passa o bilhete no lugar dele.
fn executar(mut argumentos: lexopt::Parser) -> Result<(), Box<dyn Error>> {
    match argumentos.next()? {
        Some(Short('h') | Long("help" | "ajuda")) => mostrar(USO),
        Some(Value(comando)) if comando == "ajuda" => mostrar(USO),
        Some(Value(comando)) if comando == "receber" => receber(argumentos),
        Some(Value(comando)) if comando == "enviar" => enviar(argumentos),
        Some(Value(comando)) if comando == "raiz" => raiz(argumentos),
        Some(Value(_)) => Err(lexopt::Error::from("comando desconhecido").into()),
        Some(outro) => Err(outro.unexpected().into()),
        None => Err(lexopt::Error::from("falta o comando").into()),
    }
}

fn mostrar(texto: &str) -> Result<(), Box<dyn Error>> {
    writeln!(io::stdout(), "{texto}")?;
    Ok(())
}

fn receber(mut argumentos: lexopt::Parser) -> Result<(), Box<dyn Error>> {
    let mut opcoes = receptor::Opcoes::novas(PathBuf::new());
    let mut novo_bilhete = false;
    while let Some(argumento) = argumentos.next()? {
        match argumento {
            Short('h') | Long("help" | "ajuda") => return mostrar(AJUDA_RECEBER),
            Long("escutar") => {
                opcoes.escutar = argumentos.value()?.parse_with(|texto| {
                    texto.parse().map_err(|_| "use IP:PORTA, como 0.0.0.0:4210")
                })?
            }
            Long("anunciar") => opcoes.anunciar = Some(argumentos.value()?.string()?),
            Long("novo-bilhete") => novo_bilhete = true,
            Long("sobrescrever") => opcoes.sobrescrever = true,
            Long("max-tamanho") => {
                opcoes.max_tamanho = Some(argumentos.value()?.parse_with(ler_quantidade)?)
            }
            Value(pasta) if opcoes.pasta.as_os_str().is_empty() => opcoes.pasta = pasta.into(),
            _ => return Err(argumento.unexpected().into()),
        }
    }
    if opcoes.pasta.as_os_str().is_empty() {
        return Err(lexopt::Error::from("falta a pasta de destino").into());
    }
    if !opcoes.pasta.is_dir() {
        let pasta = opcoes.pasta.display();
        return Err(format!("{pasta} não é uma pasta; crie a pasta ou informe outra").into());
    }
    let pasta = pasta_da_identidade()?;
    let identidade = Identidade::abrir(&pasta, novo_bilhete).map_err(|erro| {
        format!(
            "não deu para abrir a identidade em {}: {erro}; confira a permissão ou use FILEHAUL_HOME",
            pasta.display()
        )
    })?;
    let receptor = Receptor::iniciar(opcoes, &identidade).map_err(|erro| {
        if erro.kind() == io::ErrorKind::AddrInUse {
            return format!("{erro}; escolha outra porta com --escutar");
        }
        erro.to_string()
    })?;
    writeln!(io::stdout(), "{}", receptor.bilhete())?;
    avisar("Esperando arquivos. O bilhete acima é um segredo. Ctrl-C encerra.");
    receptor.atender()
}

fn enviar(mut argumentos: lexopt::Parser) -> Result<(), Box<dyn Error>> {
    let mut opcoes = emissor::Opcoes::default();
    let mut bilhete: Option<OsString> = None;
    let mut arquivos: Vec<PathBuf> = Vec::new();
    while let Some(argumento) = argumentos.next()? {
        match argumento {
            Short('h') | Long("help" | "ajuda") => return mostrar(AJUDA_ENVIAR),
            Long("conexoes") => {
                opcoes.conexoes = argumentos.value()?.parse_with(|texto| {
                    texto.parse().map_err(|_| "use um número inteiro de 1 a 16")
                })?
            }
            Long("limite") => opcoes.limite = Some(argumentos.value()?.parse_with(ler_quantidade)?),
            Long("nome") => opcoes.nome = Some(argumentos.value()?.string()?),
            Long("espera") => {
                opcoes.espera = argumentos.value()?.parse_with(|texto| {
                    texto
                        .parse()
                        .map(Duration::from_secs)
                        .map_err(|_| "use um número inteiro de segundos")
                })?
            }
            Value(valor) if bilhete.is_none() => bilhete = Some(valor),
            Value(arquivo) => arquivos.push(arquivo.into()),
            _ => return Err(argumento.unexpected().into()),
        }
    }
    let Some(bilhete) = bilhete else {
        return Err(lexopt::Error::from("falta o bilhete").into());
    };
    if arquivos.is_empty() {
        return Err(lexopt::Error::from("falta o arquivo").into());
    }
    if arquivos.len() > 1 && opcoes.nome.is_some() {
        return Err(lexopt::Error::from("--nome só vale com um arquivo só").into());
    }
    recusar_mesmo_nome(&arquivos)?;
    let bilhete = ler_bilhete(bilhete)?;
    if io::stderr().is_terminal() {
        // O aviso de nova tentativa apaga a linha de progresso antes de sair.
        opcoes.avisar = |mensagem| {
            ENTRE_TENTATIVAS.store(true, Ordering::Relaxed);
            avisar(&format!("\r{:LARGURA$}\r{mensagem}", ""));
        };
    }
    for (posicao, arquivo) in arquivos.iter().enumerate() {
        let resultado = enviar_um(&bilhete, arquivo, &opcoes);
        let resumo = resultado.inspect_err(|_| {
            if arquivos.len() > 1 {
                relatar_parada(&arquivos[posicao..]);
            }
        })?;
        // O arquivo já chegou: stdout fechado não vira falha.
        let _ = writeln!(io::stdout(), "{resumo}");
    }
    Ok(())
}

/// Dois arquivos com o mesmo nome no destino fariam, com `--sobrescrever`, o segundo apagar o primeiro. A comparação
/// ignora maiúsculas, como o APFS padrão e o exFAT, e a forma do acento (NFC ou NFD), como o APFS.
fn recusar_mesmo_nome(arquivos: &[PathBuf]) -> Result<(), lexopt::Error> {
    let mut nomes = HashMap::new();
    for arquivo in arquivos {
        let Some(nome) = arquivo.file_name().and_then(OsStr::to_str) else {
            continue;
        };
        if let Some(anterior) = nomes.insert(chave_do_nome(nome), arquivo) {
            let motivo = format!(
                "{} e {} teriam o mesmo nome no destino; envie um por comando, com --nome",
                anterior.display(),
                arquivo.display()
            );
            return Err(motivo.into());
        }
    }
    Ok(())
}

/// Minúsculas antes das maiúsculas: assim `ß`, `ẞ` e `SS` dão a mesma chave.
fn chave_do_nome(nome: &str) -> String {
    let composto: String = nome.nfc().collect();
    composto.to_lowercase().to_uppercase()
}

/// Recebe o arquivo que falhou e os que vinham depois dele.
fn relatar_parada(restantes: &[PathBuf]) {
    let nomes: Vec<_> = restantes
        .iter()
        .map(|arquivo| limpar(&arquivo.display().to_string()))
        .collect();
    let Some((falhou, resto)) = nomes.split_first() else {
        return;
    };
    avisar(&format!("falhou em {falhou}"));
    if !resto.is_empty() {
        avisar(&format!("não tentados: {}", resto.join(", ")));
    }
}

fn enviar_um(
    bilhete: &Bilhete,
    arquivo: &Path,
    opcoes: &emissor::Opcoes,
) -> Result<Resumo, Box<dyn Error>> {
    let (_, tamanho) = abrir_arquivo(arquivo)?;
    if !io::stderr().is_terminal() {
        return Ok(emissor::enviar(bilhete, arquivo, opcoes)?);
    }
    opcoes.progresso.store(0, Ordering::Relaxed);
    opcoes.enviados.store(0, Ordering::Relaxed);
    let resultado = thread::scope(|escopo| {
        let (enviando, acabou) = mpsc::channel::<()>();
        escopo.spawn(move || mostrar_progresso(opcoes, tamanho, &acabou));
        let resultado = emissor::enviar(bilhete, arquivo, opcoes);
        drop(enviando);
        resultado
    });
    Ok(resultado?)
}

/// Redesenha a linha até o canal fechar, e então a apaga. Os contadores voltam a zero a cada nova tentativa.
///
/// A vazão começa no primeiro bloco que vai pela rede, para nem a conferência nem o que ela reaproveita entrar na
/// conta. Esse bloco não conta: ele sai antes de o limite segurar qualquer coisa.
///
/// ponytail: a vazão é a média desde o começo ou desde a última queda; média móvel se oscilar.
fn mostrar_progresso(opcoes: &emissor::Opcoes, total: u64, acabou: &mpsc::Receiver<()>) {
    let bloco = Divisao::escolher(total).map_or(0, |divisao| u64::from(divisao.bloco()));
    let (mut inicio, mut base, mut anterior) = (Instant::now(), 0, 0);
    let mut parado_em = None;
    while acabou.recv_timeout(Duration::from_millis(200)) == Err(RecvTimeoutError::Timeout) {
        let feito = opcoes.progresso.load(Ordering::Relaxed);
        let enviados = opcoes.enviados.load(Ordering::Relaxed);
        if ENTRE_TENTATIVAS.swap(false, Ordering::Relaxed) {
            parado_em = Some(feito);
        }
        if parado_em == Some(feito) {
            continue;
        }
        if parado_em.take().is_some() || enviados == 0 || enviados < anterior {
            (inicio, base) = (Instant::now(), enviados);
        }
        anterior = enviados;
        let na_janela = enviados.saturating_sub(base + bloco);
        let linha = linha_de_progresso(feito, total, na_janela, inicio.elapsed());
        let _ = write!(io::stderr(), "\r{linha:LARGURA$}");
    }
    let _ = write!(io::stderr(), "\r{:LARGURA$}\r", "");
}

/// `na_janela` são os bytes que foram pela rede no tempo `decorrido`, de onde sai a vazão.
fn linha_de_progresso(feito: u64, total: u64, na_janela: u64, decorrido: Duration) -> String {
    let porcento = (feito.min(total) * 100).checked_div(total).unwrap_or(100);
    let andamento = format!("{porcento:>3}%  {} de {}", medida(feito), medida(total));
    if feito >= total {
        return format!("{andamento}  esperando o destino conferir");
    }
    if feito == 0 {
        return format!("{andamento}  conferindo o destino");
    }
    let vazao = na_janela as f64 / decorrido.as_secs_f64().max(0.001);
    if vazao < 1.0 {
        return andamento;
    }
    let resta = ((total - feito) as f64 / vazao).ceil() as u64;
    let (horas, minutos, segundos) = (resta / 3600, resta / 60 % 60, resta % 60);
    format!(
        "{andamento}  {}/s  resta {horas}:{minutos:02}:{segundos:02}",
        medida(vazao as u64)
    )
}

fn medida(bytes: u64) -> String {
    let (mut valor, mut unidade) = (bytes as f64, "B");
    for maior in ["KiB", "MiB", "GiB", "TiB"] {
        if valor < 1024.0 {
            break;
        }
        (valor, unidade) = (valor / 1024.0, maior);
    }
    if unidade == "B" {
        return format!("{bytes} B");
    }
    format!("{valor:.1} {unidade}")
}

/// Confere antes de abrir: abrir um FIFO ficaria esperando quem escreva nele.
fn abrir_arquivo(caminho: &Path) -> Result<(File, u64), String> {
    let explicar = |erro: io::Error| {
        let motivo = match erro.kind() {
            io::ErrorKind::NotFound => "não existe; confira o caminho".to_string(),
            io::ErrorKind::PermissionDenied => "sem permissão de leitura; ajuste com chmod".into(),
            _ => format!("não deu para ler: {erro}"),
        };
        format!("{}: {motivo}", caminho.display())
    };
    let dados = fs::metadata(caminho).map_err(explicar)?;
    if !dados.is_file() {
        return Err(format!(
            "{}: não é um arquivo comum; para uma pasta, empacote antes com tar",
            caminho.display()
        ));
    }
    Ok((File::open(caminho).map_err(explicar)?, dados.len()))
}

fn raiz(mut argumentos: lexopt::Parser) -> Result<(), Box<dyn Error>> {
    let mut arquivo: Option<PathBuf> = None;
    while let Some(argumento) = argumentos.next()? {
        match argumento {
            Short('h') | Long("help" | "ajuda") => return mostrar(AJUDA_RAIZ),
            Value(valor) if arquivo.is_none() => arquivo = Some(valor.into()),
            _ => return Err(argumento.unexpected().into()),
        }
    }
    let Some(caminho) = arquivo else {
        return Err(lexopt::Error::from("falta o arquivo").into());
    };
    let (arquivo, tamanho) = abrir_arquivo(&caminho)?;
    let divisao = Divisao::escolher(tamanho)
        .map_err(|_| format!("{}: passa do limite de 16 TiB", caminho.display()))?;
    // ponytail: uma thread, um bloco por vez; repartir como a releitura do parcial se pesar em arquivo enorme.
    let mut bloco = vec![0; divisao.trecho(0).map_or(0, |(_, comprimento)| comprimento)];
    let mut hashes = Vec::new();
    for (posicao, comprimento) in (0..divisao.blocos()).filter_map(|indice| divisao.trecho(indice))
    {
        let dados = &mut bloco[..comprimento];
        arquivo
            .read_exact_at(dados, posicao)
            .map_err(|erro| format!("{}: a leitura falhou: {erro}", caminho.display()))?;
        hashes.push(hash_do_bloco(dados));
    }
    mostrar(&bilhete::para_hex(&integridade::raiz(divisao, &hashes)))
}

fn ler_bilhete(argumento: OsString) -> Result<Bilhete, Box<dyn Error>> {
    let mut texto = argumento.to_string_lossy().into_owned();
    if texto == "-" {
        texto.clear();
        if io::stdin().is_terminal() {
            avisar("Cole o bilhete e aperte Enter:");
        }
        io::stdin().read_line(&mut texto)?;
    }
    Ok(texto.trim().parse()?)
}

fn ler_quantidade(texto: &str) -> Result<u64, &'static str> {
    let numero = texto.trim_end_matches(['K', 'M', 'G', 'T']);
    let deslocamento = match &texto[numero.len()..] {
        "" => 0,
        "K" => 10,
        "M" => 20,
        "G" => 30,
        "T" => 40,
        _ => return Err("use um número com K, M, G ou T, como 50M"),
    };
    let numero: u64 = numero
        .parse()
        .map_err(|_| "use um número inteiro, como 500K ou 50M")?;
    match numero.checked_mul(1 << deslocamento) {
        Some(quantidade) if quantidade > 0 => Ok(quantidade),
        _ => Err("precisa ser maior que zero e caber em 64 bits"),
    }
}

fn pasta_da_identidade() -> Result<PathBuf, &'static str> {
    if let Some(pasta) = std::env::var_os("FILEHAUL_HOME").filter(|pasta| !pasta.is_empty()) {
        return Ok(pasta.into());
    }
    match std::env::home_dir().filter(|pasta| !pasta.as_os_str().is_empty()) {
        Some(pasta) => Ok(pasta.join(".config/filehaul")),
        None => Err("não achei a pasta pessoal; informe uma em FILEHAUL_HOME"),
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn quantidade_com_sufixo() {
        assert_eq!(ler_quantidade("500"), Ok(500));
        assert_eq!(ler_quantidade("50M"), Ok(50 << 20));
        assert_eq!(ler_quantidade("1T"), Ok(1 << 40));
        for errado in ["", "0", "M", "5MM", "5x", "-1", "99999999T"] {
            assert!(ler_quantidade(errado).is_err(), "{errado}");
        }
    }

    #[test]
    fn linha_de_progresso_cabe_e_mostra_o_que_resta() {
        let segundos = Duration::from_secs;
        assert_eq!(
            linha_de_progresso(256 << 20, 1 << 30, 256 << 20, segundos(2)),
            " 25%  256.0 MiB de 1.0 GiB  128.0 MiB/s  resta 0:00:06"
        );
        assert!(linha_de_progresso(0, 100, 0, segundos(5)).ends_with("conferindo o destino"));
        assert!(linha_de_progresso(0, 0, 0, segundos(1)).starts_with("100%"));
        let pior = linha_de_progresso((1 << 43) - 1, 1 << 44, 1 << 43, segundos(1 << 30));
        assert!(pior.len() <= LARGURA, "{pior}");
    }
}
