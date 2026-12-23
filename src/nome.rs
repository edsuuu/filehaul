pub const NOME_MAXIMO: usize = 238;
pub const SUFIXO_PARCIAL: &str = ".filehaul-parcial";

/// Decide se um nome vindo da rede pode virar arquivo na pasta de destino.
///
/// O sufixo reservado não diferencia maiúsculas: no APFS padrão, `x.FILEHAUL-PARCIAL` é o parcial de `x`.
///
/// # Errors
/// O motivo da recusa, pronto para ser mostrado.
pub fn validar(nome: &str) -> Result<(), &'static str> {
    if nome.is_empty() || nome.len() > NOME_MAXIMO {
        return Err("o nome precisa ter de 1 a 238 bytes");
    }
    if nome.contains(|letra: char| letra.is_control() || r#"/\:*?"<>|"#.contains(letra)) {
        return Err("o nome tem caractere de controle ou um de / \\ : * ? \" < > |");
    }
    if nome.contains(engana_a_leitura) {
        return Err("o nome tem caractere invisível de formatação");
    }
    if nome.starts_with('.') || nome.ends_with([' ', '.']) {
        return Err("o nome não pode começar com ponto nem terminar com espaço ou ponto");
    }
    if nome.to_ascii_lowercase().ends_with(SUFIXO_PARCIAL) {
        return Err("o nome termina com .filehaul-parcial, que é reservado");
    }
    if reservado_no_windows(nome) {
        return Err("o nome é reservado no Windows");
    }
    Ok(())
}

/// Texto vindo da rede, sem sequência que o terminal interprete ou que engane quem lê.
pub fn limpar(texto: &str) -> String {
    texto.replace(
        |letra: char| letra.is_control() || engana_a_leitura(letra),
        "\u{FFFD}",
    )
}

fn engana_a_leitura(letra: char) -> bool {
    matches!(letra, '\u{061C}' | '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}')
}

fn reservado_no_windows(nome: &str) -> bool {
    let base = nome.split('.').next().unwrap_or(nome).to_ascii_uppercase();
    if matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL") {
        return true;
    }
    let numero = base
        .strip_prefix("COM")
        .or_else(|| base.strip_prefix("LPT"));
    numero.is_some_and(|numero| matches!(numero.as_bytes(), [b'1'..=b'9']))
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn nome_maximo_com_o_sufixo_cabe_em_255_bytes() {
        assert_eq!(NOME_MAXIMO + SUFIXO_PARCIAL.len(), 255);
    }

    #[test]
    fn aceita_nome_comum_ate_238_bytes() {
        for nome in [
            "video.mkv",
            "férias de verão.tar.gz",
            "com10.txt",
            "console",
            &"a".repeat(238),
        ] {
            assert_eq!(validar(nome), Ok(()), "{nome}");
        }
    }

    #[test]
    fn recusa_nome_hostil() {
        let longo = "a".repeat(239);
        let hostis = [
            "",
            &longo,
            "../fora",
            "a/b",
            "a\\b",
            "a\0b",
            "a\nb",
            "a\u{7f}",
            "a:b",
            "a\u{202e}b",
            "\u{feff}a",
            ".",
            "..",
            ".oculto",
            "a ",
            "a.",
            "x.filehaul-parcial",
            "x.FILEHAUL-Parcial",
            "con",
            "NUL.txt",
            "lpt9.a.b",
        ];
        for nome in hostis {
            assert!(validar(nome).is_err(), "{nome:?}");
        }
    }

    #[test]
    fn limpar_tira_o_que_o_terminal_interpreta() {
        assert_eq!(
            limpar("a\u{1b}[31m\u{9b}b\u{202e}ç"),
            "a\u{fffd}[31m\u{fffd}b\u{fffd}ç"
        );
    }
}
