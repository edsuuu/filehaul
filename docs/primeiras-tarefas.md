# Primeiras tarefas

Tarefas pequenas para quem chega. Abra uma issue dizendo qual vai fazer, para não haver duas pessoas na mesma. Como preparar o ambiente: [CONTRIBUTING.md](../CONTRIBUTING.md).

1. **`filehaul --version`.** Hoje não existe. Mostrar a versão do `Cargo.toml` (`env!("CARGO_PKG_VERSION")`), com um caso em `tests/cli.rs`. Arquivo: `src/main.rs`.
2. **Sufixos `KiB`, `MiB`, `GiB`.** `--limite` e `--max-tamanho` aceitam `50M`, mas não `50MiB`, que é como o próprio programa mostra os tamanhos. Arquivo: `src/main.rs`, função `ler_quantidade`.
3. **Vazão por média móvel.** A vazão do andamento é a média desde o começo ou desde a última queda (comentário `ponytail:` em `mostrar_progresso`).
4. **`filehaul raiz` com várias threads.** Lê um bloco por vez. A releitura do parcial no receptor já usa quatro threads.
5. **Vetores de raiz no `conferir.py`.** Hoje só o Rust confere o BLAKE3 dos vetores de `spec/vetores/raiz.json`. A segunda implementação refaz a entrada da raiz, mas não o hash. Cuidado: a regra do script é usar só a biblioteca padrão.
6. **Medir no Linux.** Rodar `cargo test --locked` e `python3 bench/comparar.py` numa distribuição Linux e contar o que quebrou, com a saída.
7. **Medir entre duas máquinas.** Enviar um arquivo grande por uma rede de verdade, derrubar o Wi-Fi no meio e relatar o que o filehaul fez.
