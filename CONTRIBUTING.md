# Como contribuir

Obrigado por ajudar. Issues e pull requests em português ou inglês.

## Antes de começar

- Procure uma issue igual. Para mudança grande, abra uma issue antes do código.
- Quem chega agora pode começar por [docs/primeiras-tarefas.md](docs/primeiras-tarefas.md).
- Falha de segurança não vai em issue: veja [SECURITY.md](SECURITY.md).
- Vale o [código de conduta](CODE_OF_CONDUCT.md).

## Preparar

Rust 1.91 ou mais novo (o projeto usa o 1.97), compilador C e Python 3.

```sh
cargo build --locked
cargo test --locked
```

Os testes usam as portas 4560 a 4565 em `127.0.0.1` e gravam só em pastas temporárias próprias.

## Antes de abrir o PR

O que a CI roda, em Linux e macOS:

```sh
cargo fmt --check
cargo clippy --locked -- -D warnings
cargo test --locked
python3 spec/conferir.py
python3 tools/conferir_site.py
```

## Regras da casa

- O domínio (`quadro`, `bilhete`, `nome`, `integridade`, `sessao`) não toca rede nem disco. O mapa dos módulos está em [docs/arquitetura.md](docs/arquitetura.md).
- `unsafe` é proibido no crate.
- Dependência nova só com motivo escrito em [docs/decisoes.md](docs/decisoes.md) e versão exata no `Cargo.toml`.
- Mensagens e ajuda em português, dizendo o que houve e o que fazer.
- Correção de defeito vem com um teste que falha sem ela.
- Commits pequenos, com o prefixo do assunto (`feat:`, `fix:`, `docs:`, `test:`).

## Mudar o protocolo

Qualquer mudança nos bytes ou nas regras de [spec/filehaul-1.md](spec/filehaul-1.md) pede `filehaul/2`. A série 1.x só esclarece o texto ou acrescenta código de `ERRO`. Mudança na especificação leva junto os vetores em `spec/vetores/`.

## Página e mídia

`site/` é HTML, CSS e JavaScript sem build, e `docs/design-system.html` mostra cada componente. Números de desempenho vêm só de `docs/comparacao.md`. Para regravar o vídeo e os prints (macOS, com Google Chrome e `ffmpeg`):

```sh
cargo build --release --locked
python3 tools/midia.py
```

Para só reescrever a guia da página a partir da gravação que já existe, `python3 tools/midia.py --indice`.

Mudou a página ou o design system? O teste de tela pede Node 22 ou mais novo:

```sh
cd qa
npm ci
npx playwright install
npm test
```

## Licença

Ao contribuir, você concorda que a sua contribuição é distribuída sob a licença [Apache-2.0](LICENSE).
