# filehaul: plano

Objetivo e critérios em `docs/objetivo.md`. Módulos, protocolo e decisões em `docs/arquitetura.md`. Os números de critério abaixo são os de `docs/objetivo.md`. Esta é a segunda versão do plano: a primeira foi reprovada na revisão, e o que mudou está em `docs/decisoes.md`.

## Regras para todas as tarefas

- Compilação, testes e carga passam pela fila, com 2 jobs:
  ```
  export CARGO_BUILD_JOBS=2
  VEZ="python3 ../programa/bin/vez"
  $VEZ pesado 3 cargo test --locked --test <nome>
  ```
- Tudo que abre janela ou gera imagem: `$VEZ tela 1 <comando>`. Só Chrome sem janela (`--headless=new`, com `--user-data-dir` numa pasta temporária); nunca captura da tela.
- Portas, sempre em `127.0.0.1`: `ponta_a_ponta` 4560, `hostil` 4561, `retomada` 4562 e 4563, `paralelo` 4564, `cli` 4565, `bench` 4566 (filehaul) e 4567 (`sshd`), QA 4568 e 4569. Dentro de um arquivo de teste, os testes que usam a mesma porta rodam em série (uma trava estática).
- Temporários só em pasta nova no padrão `mktemp -d /private/tmp/filehaul-XXXXXX` (`tests/apoio/mod.rs` tem a função). `FILEHAUL_HOME` aponta para dentro dela em todo teste. Cada tarefa apaga o que criou e encerra só os processos que iniciou. Imagem de disco de teste é montada dentro dessa pasta (`hdiutil attach -nobrowse -mountpoint`) e desmontada pelo próprio teste.
- `Cargo.lock` versionado; versões exatas no `Cargo.toml`. Dependência nova só com motivo escrito em `docs/decisoes.md`.
- Commits pequenos, só com os arquivos da tarefa: `git commit -- <arquivos>`. Sem push.
- Uma tarefa só edita os arquivos listados nela. Função auxiliar de teste nova fica no arquivo de teste da própria tarefa, não em `tests/apoio/mod.rs`.
- Não medido ou não testado vai escrito assim em `docs/decisoes.md`.

## Ordem

```
T1 → T2 → T3 → T4 → T5 → T6 → T7 → T8 → T9
```

Tudo em série. É um crate só, e T3 e T4 editam `src/receptor.rs` e `src/destino.rs`: em paralelo, uma edição pela metade de uma quebra a compilação da outra.

## T1. Fio de ponta a ponta

- Papel: dev-back. Modelo: opus. Effort: high. Depende de: nada.
- Arquivos: `Cargo.toml`, `Cargo.lock`, `.gitignore`, `src/lib.rs`, `src/main.rs`, `src/quadro.rs`, `src/bilhete.rs`, `src/nome.rs`, `src/integridade.rs`, `src/canal.rs`, `src/destino.rs`, `src/sessao.rs`, `src/receptor.rs`, `src/emissor.rs`, `tests/apoio/mod.rs`, `tests/ponta_a_ponta.rs`, `spec/filehaul-1.md` (rascunho 0.1, só o que o fio implementa).
- Resultado: `filehaul receber DIR --escutar 127.0.0.1:4560` imprime o bilhete e fica no ar até ser interrompido, atendendo um envio depois do outro; `filehaul enviar BILHETE ARQUIVO` envia por uma conexão TLS 1.3 com pino, o receptor confere cada bloco e a raiz, e o nome final só aparece depois de `CONCLUIDO`. As duas pontas imprimem a linha `concluido …`; o receptor imprime uma por arquivo e segue. `destino` já corta o parcial maior que a oferta ao abrir e confere o tamanho antes de finalizar. `quadro` já codifica `VIVO`, e as duas pontas o ignoram na leitura. `main.rs` já lê todas as opções da arquitetura, inclusive `-` no lugar do bilhete, e as entrega em `emissor::Opcoes` e `receptor::Opcoes`, que já têm os campos de prazo; o módulo recusa com mensagem clara a opção que ainda não implementa (`--conexoes` diferente de 1, `--sobrescrever`, `--max-tamanho`, `--espera`, mais de um arquivo). `--limite` e `--nome` já funcionam. Todos os módulos existem com as funções públicas que as próximas tarefas preenchem: `destino` com abrir, gravar bloco, ler bloco, tamanho e finalizar; `nome` com validar (limite de 238 bytes) e limpar texto para o terminal. `tests/apoio/mod.rs` tem: pasta temporária, arquivo determinístico por semente, iniciar receptor e ler o bilhete, matar processo.
- Prova: `$VEZ pesado 3 cargo test --locked --test ponta_a_ponta`. O teste cobre: 64 MiB chegam iguais; um segundo arquivo enviado ao mesmo receptor, sem reiniciá-lo, chega igual; só existe o parcial durante o envio; parcial plantado maior que o arquivo: o final tem o tamanho da origem e é igual a ela; pino com 1 bit trocado falha antes de qualquer byte de aplicação; certificado certo com chave errada falha; token errado não cria nada.
- Critérios: 1 (sem `filehaul raiz`), 2, 4, 5.

## T2. Especificação 1.0 e vetores de teste

- Papel: staff. Modelo: opus. Effort: high. Depende de: T1.
- Arquivos: `spec/filehaul-1.md`, `spec/vetores/quadros.json`, `spec/vetores/bilhete.json`, `spec/vetores/raiz.json`, `spec/vetores/nomes.json`, `spec/conferir.py`, `tests/vetores.rs`, `src/quadro.rs`, `src/bilhete.rs`, `src/integridade.rs`, `src/nome.rs`.
- Resultado: especificação completa, versão 1.0, sem citar a implementação: escopo, termos (DEVE, NÃO DEVE, PODE), canal, bilhete, quadros, sequência e estados das duas pontas, integridade, retomada, regra de nome, limites, códigos de erro, considerações de segurança, política de versão. Ela traz como norma o que a revisão acrescentou: `VIVO`, prazos de leitura e de escrita e entrega do `ERRO`; `ERRO` 4 como único código temporário; corte do parcial maior e conferência do tamanho antes de finalizar; conclusão idempotente, com e sem sobrescrita; antes do token, só `OLA` de 16 bytes; oferta de até 2^20 blocos e 2^44 bytes, com a regra de escolha do bloco; nome de até 238 bytes; o bilhete como segredo que não deve ir em argumento de processo; o teto de memória do receptor. Vetores: cada quadro em hex com seus campos, `VIVO` incluído; quadros inválidos com o erro esperado, entre eles `OLA` de 15 e de 17 bytes e oferta de 2^20 + 1 blocos; bilhetes válidos e inválidos; raiz para 0 byte, 1 byte, um bloco exato, um bloco + 1 byte e 3 blocos, com os `H_i` e a entrada da raiz em hex (dados gerados por regra descrita na especificação); nomes válidos e inválidos, um por regra, com 241 bytes válido e 242 inválido. Os quatro módulos de domínio seguem a especificação, inclusive o decodificador com limite por estado da conexão e a validação da oferta. `spec/conferir.py` (só biblioteca padrão) refaz quadros, bilhetes e nomes por uma segunda implementação; os vetores de raiz ficam conferidos só pelo Rust, e isso fica escrito.
- Prova: `$VEZ pesado 3 cargo test --locked --test vetores && python3 spec/conferir.py`. O teste inclui 100 mil entradas pseudoaleatórias no decodificador, sem pânico e sem alocação acima do limite.
- Critérios: 7 (a regra), 15.

## T3. Receptor diante de entrada hostil

- Papel: dev-back. Modelo: opus. Effort: high. Depende de: T2.
- Arquivos: `src/destino.rs`, `src/receptor.rs`, `tests/hostil.rs`.
- Resultado: parcial aberto com `O_NOFOLLOW`, só arquivo regular, só com `nlink == 1` (se for maior, remove o nome do parcial e cria outro), com trava exclusiva e corte do parcial maior depois da trava; nome final por `hard_link`, sem sobrescrever; conferência de hard link ao iniciar `receber`, com recusa antes do bilhete; `--sobrescrever` e `--max-tamanho` funcionando; disco cheio vira `ERRO` 6 com o parcial mantido; teto de 64 conexões, 10 s até o `OLA` e só `OLA` de 16 bytes antes do token; oferta acima de 2^20 blocos ou de 2^44 bytes vira `ERRO` 5 antes de abrir arquivo; depois de enviar `ERRO`, o receptor fecha a escrita e descarta o que chegar antes de fechar; token comparado em tempo constante; nenhum comprimento da rede vira alocação antes do limite.
- Prova: `$VEZ pesado 3 cargo test --locked --test hostil`. Um cliente malicioso, montado com `canal` e `quadro`, envia: cada nome inválido de `spec/vetores/nomes.json`; tamanho 2^64−1; 2^50 bytes com bloco de 64 KiB; quadro acima do limite; antes do `OLA`, um quadro de outro tipo e um `OLA` que declara 16 MiB, em 64 conexões ao mesmo tempo; bloco fora da faixa, com hash errado e maior que o bloco; `ENTRAR` com sessão inexistente; `BLOCO` antes de `OFERTA`; conexão que nunca manda `OLA`. O teste também planta symlink no nome final e no parcial, um FIFO no parcial, um parcial que é hard link de um arquivo de fora (o de fora fica intacto e a transferência conclui) e um arquivo já existente de outro tamanho. Só no macOS: numa imagem exFAT criada com `hdiutil`, `receber` sai com 1 antes do bilhete, e `receber --sobrescrever` recebe um arquivo igual. Em todos os casos nada é criado nem alterado fora do esperado; depois o receptor atende uma transferência válida e o RSS dele (`ps -o rss=`) fica abaixo de 300 MiB.
- Critérios: 7, 8, 9, 23.

## T4. Retomada, sinal de vida e conclusão idempotente

- Papel: dev-back. Modelo: opus. Effort: xhigh. Depende de: T3.
- Arquivos: `src/sessao.rs`, `src/emissor.rs`, `src/receptor.rs`, `src/destino.rs`, `tests/retomada.rs`.
- Resultado: o receptor calcula os hashes do parcial e responde `TENHO`; o emissor pula o bloco que o receptor já tem e conta em `reaproveitados`; reconexão com espera crescente até `--espera`, reaproveitando a tabela de hashes em memória; origem que muda de tamanho ou data durante o envio vira `ERRO` 11 e saída diferente de 0. Sinal de vida: `VIVO` a cada 10 s nas três fases da arquitetura, prazo de leitura e de escrita de 60 s nas duas pontas, `VIVO` contando como progresso para `--espera`, e o receptor larga a releitura quando o `VIVO` não sai. `ERRO` 4 é temporário: o emissor espera e tenta de novo, com a mensagem da arquitetura. O emissor confere entre quadros se chegou `ERRO`. Conclusão idempotente: nome final do mesmo tamanho é conferido só para leitura, raiz igual conclui sem gravar, `BLOCO` recebe `ERRO` 3; com `--sobrescrever`, o `BLOCO` na conferência cria o parcial e devolve `ERRO` 4.
- Prova: `$VEZ pesado 3 cargo test --locked --test retomada`. Com 128 MiB e `--limite 32M`: `kill -9` no emissor depois de 30% e repetição do comando (chega igual, `reaproveitados` ≥ 25%); `kill -9` no receptor depois de 30% e reinício em até 10 s (o emissor em execução conclui sozinho); 1 byte trocado no parcial; parcial truncado fora de múltiplo do bloco; parcial maior que a nova origem de mesmo nome, com `cmp`; origem de 0 byte sobre parcial existente, com `cmp`; origem alterada durante o envio. Pela biblioteca, no mesmo processo, com prazo de 1 s: releitura do parcial atrasada por `atraso_teste` além do prazo, e a retomada conclui sem reconectar; cliente montado com `canal` e `quadro` que abre a sessão, manda um bloco e fica calado com o socket aberto, seguido do envio normal, que conclui. Conclusão: cliente montado que manda tudo e fecha sem ler o `CONCLUIDO`, seguido do envio normal, que sai com 0 e `enviados=0` sem mudar inode nem data do arquivo; arquivo de mesmo tamanho e conteúdo diferente no destino: saída 3 e arquivo intacto; o mesmo com `--sobrescrever`: chega igual.
- Critérios: 3, 10, 11, 12, 19, 20, 21, 22.

## T5. Conexões paralelas e vazão

- Papel: dev-back. Modelo: opus. Effort: medium. Depende de: T4.
- Arquivos: `src/emissor.rs`, `src/receptor.rs`, `src/sessao.rs`, `tests/paralelo.rs`.
- Resultado: `--conexoes N` de 1 a 16, padrão 4: conexões extras com `ENTRAR`, blocos distribuídos por contador atômico, `FIM` só depois de todas terminarem, receptor espera os blocos pendentes antes de comparar a raiz. `VIVO` vale em cada conexão, e a principal o manda enquanto espera as extras. `--limite` vale para a soma das conexões. A retomada funciona com os buracos que o envio paralelo deixa, e o hash do parcial usa mais de uma thread. O custo de reler o parcial (GiB por segundo nesta máquina) vai para `docs/decisoes.md`.
- Prova: `$VEZ pesado 3 cargo test --locked --release --test paralelo -- --include-ignored`. Cobre: 256 MiB iguais com 4 e com 16 conexões; queda no meio do envio paralelo e retomada; com prazo de 1 s pela biblioteca e limite baixo, um envio de 4 conexões em que cada uma passa mais que o prazo sem mandar bloco conclui sem reconectar; e, marcado `#[ignore]` por depender de carga, 1 GiB com 4 conexões a pelo menos 1,3 vez a vazão de 1 conexão.
- Critérios: base do 13.

## T6. Linha de comando, progresso e README

- Papel: dev-back. Modelo: sonnet. Effort: medium. Depende de: T5.
- Arquivos: `src/main.rs`, `tests/cli.rs`, `README.md`, `README.en.md`.
- Resultado: ajuda em português para cada comando; linha de progresso no stderr quando é terminal; sem sequência de controle fora de terminal e sem cor com `NO_COLOR`; códigos de saída 0, 1, 2 e 3 conforme a arquitetura; `filehaul raiz ARQUIVO`; vários arquivos num `enviar`, um por vez, parando no primeiro erro e dizendo quais não foram tentados; bilhete por `-`; cada mensagem de erro diz o que houve e o que fazer; texto vindo da rede passa pela limpeza antes de ir ao terminal. README: o que é, instalação (Rust e compilador C), uso em dois terminais, que o receptor fica aberto e como encerrá-lo, retomada e repetição do comando, o que é o bilhete, por que passá-lo por `-` em máquina compartilhada e como trocá-lo, volume sem hard link e `--sobrescrever`, limites conhecidos (os de `docs/objetivo.md`), apontadores para a especificação e para a comparação. `README.en.md` curto.
- Prova: `$VEZ pesado 3 cargo test --locked --test cli`. Cobre ajuda, códigos de saída, formato da linha `concluido`, raiz igual nas três fontes, saída sem `\r` nem `ESC` quando o stderr não é terminal; três arquivos com `kill -9` no terceiro e repetição do comando (saída 0, os dois primeiros com `enviados=0` e sem mudar inode nem data); `enviar -` com o bilhete na entrada padrão, sem o bilhete em `ps -o args=`.
- Critérios: 1, 16 (o texto), 18, 24.

## T7. Comparação com scp e rsync

- Papel: tester. Modelo: sonnet. Effort: medium. Depende de: T6.
- Arquivos: `bench/comparar.py`, `docs/comparacao.md`.
- Resultado: o script cria a pasta temporária, sobe um `sshd` sem privilégio em `127.0.0.1:4567` com chaves temporárias (linha de comando em `docs/arquitetura.md`) e o receptor em 4566, e mede com o binário de release. O tempo do filehaul vai do início do `enviar` até ele sair, com o `sync_all` do receptor dentro. Cenário A: arquivo inteiro, 5 rodadas por ferramenta, mediana. Cenário B: corte em 50% com todos limitados a 50 MiB/s e tempo até concluir (o `scp` reenvia tudo; o `rsync` usa o que o openrsync do macOS oferecer para arquivo parcial, e a opção usada fica registrada). Integridade conferida em toda rodada. `docs/comparacao.md` sai com máquina, versões, método, tabela e o que a medição não cobre, e diz que `scp` e `rsync` não fazem `fsync` por padrão, enquanto o filehaul faz. Nenhum número do protótipo entra nesse documento. O script sai com código diferente de 0 se a integridade falhar ou se os critérios 13 e 14 não forem atingidos.
- Prova: `$VEZ pesado 3 cargo build --release --locked && $VEZ pesado 3 python3 bench/comparar.py --tamanho 2G --rodadas 5`.
- Critérios: 13, 14.

## T8. Página, licença, comunidade e CI

- Papel: dev-front. Modelo: sonnet. Effort: high. Depende de: T7.
- Arquivos: `site/index.html`, `site/estilo.css`, `tools/midia.py`, `tools/conferir_site.py`, `LICENSE` (Apache-2.0), `NOTICE`, `CONTRIBUTING.md`, `CODE_OF_CONDUCT.md`, `SECURITY.md`, `.github/ISSUE_TEMPLATE/bug.yml`, `.github/ISSUE_TEMPLATE/ideia.yml`, `.github/ISSUE_TEMPLATE/config.yml`, `.github/PULL_REQUEST_TEMPLATE.md`, `.github/workflows/ci.yml`, `docs/primeiras-tarefas.md`.
- Resultado: página estática sem build e sem requisição externa, com os tokens e a direção de `docs/arquitetura.md` (skill `front-end-design-system`): o que é, uso em dois comandos, vídeo, prints, tabela só com os números de `docs/comparacao.md` (com máquina e data; nenhum do protótipo), como a retomada funciona, modelo de segurança, limites, apontadores para a especificação. AA, teclado, foco visível, `prefers-reduced-motion`. `tools/midia.py` (biblioteca padrão): grava uma sessão real por pty em `.cast` e a transforma em PNG e MP4 com Chrome sem janela e `ffmpeg`, em poucas execuções do Chrome. A tarefa gera uma primeira mídia real para provar a ferramenta; a T9 regrava. CI em `ubuntu-latest` e `macos-latest`, ações fixadas por SHA: `cargo fmt --check`, `cargo clippy --locked -- -D warnings`, `cargo test --locked`, `python3 spec/conferir.py`. Contato do código de conduta e de segurança pelo recurso de relato privado do GitHub, sem e-mail pessoal. `docs/primeiras-tarefas.md` lista tarefas pequenas para quem chega.
- Prova: `python3 tools/conferir_site.py && ruby -ryaml -e 'YAML.load_file(".github/workflows/ci.yml")' && $VEZ pesado 3 cargo fmt --check && $VEZ pesado 3 cargo clippy --locked -- -D warnings`. `conferir_site.py` falha com link ou arquivo local inexistente, imagem sem `alt`, recurso externo, falta de `prefers-reduced-motion` ou par de cor de texto abaixo de 4,5:1.
- Critérios: preparo do 17 e dos itens 4 e 5 do fim do programa.

## T9. QA com prints e vídeo reais

- Papel: qa. Modelo: sonnet. Effort: high. Depende de: T8.
- Arquivos: `qa/validar.sh`, `docs/validacao.md`, `site/midia/` (PNG, `demo.mp4`, `.cast`), `README.md` (só a seção de limites, se a validação achar um novo).
- Resultado: o QA instala seguindo só o README, numa pasta temporária, e executa os critérios 1 a 16, 18, 20, 23 e 24 com o binário instalado, nas portas 4568 e 4569. Os critérios 19, 21 e 22 pedem cliente montado ou prazo reduzido, que o binário não oferece: a evidência deles é a execução de `cargo test --locked --test retomada`, com a saída registrada. `docs/validacao.md` traz, por critério, o comando, o resultado e passou ou falhou; o 17 fica como pendente do dono. Prints reais de envio, retomada depois de queda, recusa de nome hostil e comparação; vídeo de até 60 s com envio, queda, retomada e conclusão, gravados com `tools/midia.py` sob `$VEZ tela 1`. O que falhar vira item numerado no fim de `docs/validacao.md`, sem ser anunciado como pronto.
- Prova: `$VEZ pesado 3 sh qa/validar.sh && ffprobe -v error -show_entries format=duration -of csv=p=0 site/midia/demo.mp4 && python3 tools/conferir_site.py`.
- Critérios: todos; fecha os itens 1, 2 e 5 do fim do programa no que não depende de publicar.

## Riscos

1. Verificador de pino escrito errado aceita um intermediário. Mitigação: usa a verificação de assinatura do provedor; teste com certificado certo e chave errada na T1.
2. Loopback não representa rede com perda ou latência, e simular isso pede `sudo`. A v1 afirma só o que mediu; a comparação entre duas máquinas fica para o dono. Queda de rede sem FIN nem RST só é simulada por cliente calado com o socket aberto (T4).
3. Máquina dividida deixa a medição ruidosa. Mitigação: mediana de 5 rodadas, limiar folgado (a remedição da revisão deu cerca de 2,5 vezes o `scp` com `sync_all` no tempo; o critério exige 1,3), fila `vez pesado`.
4. Retomar relê o que já foi transferido, nos dois lados; em arquivo de centenas de GB isso leva de minutos a dezenas de minutos. O `VIVO` impede que a espera derrube a conexão, mas o tempo continua lá. Medir na T5 e escrever no README. Nenhum teste usa arquivo maior que 2 GiB: o caso de centenas de GB só é exercitado pelo atraso artificial da T4.
5. Linux não roda nesta máquina (Docker parado, sem compilador C cruzado para o `aws-lc-rs`). Só a CI cobre, depois da publicação. O teste de exFAT é só de macOS.
6. `aws-lc-rs` exige compilador C em quem instala por `cargo install`.
7. O `rsync` do macOS é o openrsync, com menos opções que o rsync 3. A comparação registra a versão e a opção usada.
8. Bilhete vazado permite gravar arquivos novos no destino até ser trocado. Passado como argumento, aparece em `ps` e no histórico do shell; `-` evita isso, e o README diz.
9. `hard_link` não existe em FAT e exFAT. `receber` recusa ao iniciar e aponta `--sobrescrever`, que nesses volumes troca o arquivo de mesmo nome que já existir.
10. Vetores gerados pela mesma implementação que testam. Mitigação parcial: `spec/conferir.py` para quadros, bilhetes e nomes.
11. Um emissor com bilhete que abra as 64 conexões com blocos de 16 MiB, cada uma com uma oferta de 2^20 blocos, leva o receptor a cerca de 3 GiB de memória (medido na T2: 49 MiB por conexão). Não reduzido na v1; fica escrito na especificação e no README.
12. A T4 concentra retomada, sinal de vida, `ERRO` 4 e conclusão idempotente, nos mesmos quatro arquivos. É a tarefa mais arriscada do plano; por isso effort xhigh e a lista de casos na prova.
13. Depois de uma queda sem aviso, o emissor espera até 60 s pelo `ERRO` 4 passar. Fica escrito no README.

## Depende do dono

- Publicar em `edsuuu/filehaul` e ligar o GitHub Pages; só então a CI roda e o critério 17 tem evidência.
- Confirmar o nome antes de publicar (disponibilidade no GitHub e no crates.io não foi consultada).
- Comparação entre duas máquinas reais, com rede de verdade, incluindo queda de Wi-Fi no meio de um envio.
