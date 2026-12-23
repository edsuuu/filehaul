# filehaul: validação

Validação do produto pronto em 2026-12-23, commit `bf92a25`, Apple M2, macOS 27.2.1 arm64, rustc 1.97.1, tudo em `127.0.0.1`.

Resultado: os 24 critérios passaram. O 17 (CI) passou depois de publicar. Nenhum defeito novo.

É a primeira rodada completa depois da correção da vazão. Tudo abaixo foi executado de novo neste commit, a partir de um clone novo, salvo onde está escrito que não.

## Como repetir

```sh
sh qa/validar.sh
```

Instala com `cargo install --path . --locked` e confere os critérios com o binário instalado. Pede o OpenSSL do Homebrew no critério 4 e levou perto de 30 minutos. Nesta validação saiu com 0.

A pasta [evidencias/qa](evidencias/qa/validar.txt) guarda a saída completa de uma rodada anterior, do mesmo dia, no commit `6beb9e7`. Os números deste documento são da rodada nova.

Nas tabelas, "igual" é `cmp` sem diferença.

## Instalação só pelo README

Clone novo, `HOME` vazio e nenhum crate em cache: `cargo install --path . --locked` baixou as dependências, compilou em 1 min 6 s, sem aviso, e saiu com 0. Rust e o compilador C já estavam na máquina.

Em dois terminais (pty), só com os comandos do README: `receber`, `enviar`, `raiz`, Ctrl-C na origem e o mesmo comando de novo. O arquivo de 300 MiB chegou igual nas duas vezes, com a mesma raiz no emissor, no receptor e no `raiz`. A retomada mostrou `enviados=155189248 reaproveitados=159383552`. Com `--limite 60M`, a vazão dela foi de 29,8 a 55,6 MiB/s, sem passar do limite.

O receptor rodou sempre com `--escutar 127.0.0.1`, opção que o README dá para uma máquina só.

## Critérios

| # | Comando ou cenário | Resultado observado | Veredito |
| --- | --- | --- | --- |
| 1 | `receber`, `enviar` de 1 GiB e de um segundo arquivo, `filehaul raiz` | saídas 0, os dois iguais, receptor no ar, a mesma raiz nas três fontes | passou |
| 2 | amostra do destino a cada 0,1 s; `FIM` com raiz errada | 29 amostras só com `c2.bin.filehaul-parcial`; `ERRO` 9 e nenhum nome final | passou |
| 3 | `touch` e `echo >>` na origem durante o envio | saída 1, "mudou durante o envio", sem arquivo final | passou |
| 4 | `openssl s_server` com a identidade do receptor, pino certo e com 1 bit trocado; `cargo test --test ponta_a_ponta pino_trocado` | 51 bytes de aplicação com o pino certo, 0 com o trocado, saída 1. Certificado sem a chave: só pelo teste, que passou | passou |
| 5 | bilhete com o último dígito do token trocado | saída 3, "código 1", destino vazio | passou |
| 6 | `openssl s_client -tls1_2` e `-tls1_3 -alpn filehaul/1` | 1.2 falha com "alert protocol version"; 1.3 fecha com ALPN `filehaul/1` | passou |
| 7 | `OFERTA` hostil com cada nome inválido; `enviar --nome` com cada válido | 47 de 47 com `ERRO` 2 e nada criado; 21 de 21 iguais | passou |
| 8 | symlink no nome e no parcial, hard link no parcial, nome já existente | saída 3 nos symlinks e nos arquivos diferentes, alvos intactos; com hard link conclui e o de fora fica intacto | passou |
| 9 | 9 entradas hostis pelo `openssl s_client`, depois um envio válido; `/usr/bin/time -l` | `ERRO` 7, 8 ou 5 em todas; envio válido saiu 0; pico de 21 MiB | passou |
| 10 | `kill -9` no emissor aos 30% de 1 GiB, `--limite 100M` | `reaproveitados=327155712` (mínimo 268435456), igual | passou |
| 11 | `kill -9` no receptor aos 30%, de volta em 3 s | o mesmo emissor reconectou, saída 0, igual | passou |
| 12 | byte 1000 do parcial invertido entre a queda e a retomada | saída 0, igual | passou |
| 13 | `bench/comparar.py`, 2 GiB, 5 rodadas | filehaul 2,63 s (778 MiB/s), scp 10,80 s, rsync 16,04 s: 4,10 vezes o scp e 6,10 vezes o rsync | passou |
| 14 | o mesmo script, corte em 50% a 50 MiB/s | filehaul concluiu em 21,08 s; scp reenviou em 47,09 s | passou |
| 15 | `cargo test --locked --test vetores` | 8 testes passaram, com o das 100 mil entradas; a especificação declara a versão 1.0 | passou |
| 16 | só o README: instalar, `receber`, `enviar`, `raiz`, em dois terminais | arquivo igual e a mesma raiz | passou |
| 17 | CI em Ubuntu e macOS | primeira execução no GitHub: macOS verde e um teste reprovado no Ubuntu, por limite de tempo calibrado só no macOS; corrigido, as duas passaram | passou |
| 18 | `enviar a b c`, `kill -9` durante `c`, repetir | `a` e `b` com `enviados=0`, mesmo inode e data; `c` retomou, igual | passou |
| 19 | proxy TCP que atrasa a resposta e corta quando o nome final aparece; depois, o mesmo envio | o primeiro envio saiu 2 sem ler `CONCLUIDO`; o repetido saiu 0 com `enviados=0`, mesmo inode e data. Outro conteúdo do mesmo tamanho: saída 3, intacto. O teste `queda_depois_do_nome_final_repete_sem_regravar` também passou | passou |
| 20 | parcial de 20 MiB, origem de 5 MiB e de 0 byte | saída 0, final com o tamanho e o conteúdo da origem | passou |
| 21 | `cargo test --locked --test retomada` | `com_prazo_de_1_segundo_o_sinal_de_vida_segura_a_conexao` passou (cenário `releitura_demorada`) | passou, só pela suíte |
| 22 | proxy que cala a conexão no meio e mantém o socket aberto; depois, o mesmo arquivo direto ao receptor | o segundo emissor avisou, esperou e saiu 0 em 61,2 s, igual, com o prazo padrão de 60 s. O teste de prazo de 1 s também passou | passou |
| 23 | imagem exFAT criada com `hdiutil`, sem `sudo` | saída 1 sem bilhete, com o motivo e a saída; com `--sobrescrever`, igual | passou |
| 24 | `filehaul enviar - ARQUIVO < bilhete.txt` e `ps -o args=` | saída 0, os argumentos não têm o bilhete | passou |

Queda de rede pelo mesmo proxy, fora dos critérios: conexões cortadas aos 80 MiB de 200 MiB e rede de volta em 4 s. O emissor continuou rodando, reconectou e saiu 0, igual, com `reaproveitados=83886080`.

O que a CI vai rodar, executado aqui no macOS: `cargo fmt --check`, `cargo clippy --locked -- -D warnings`, `cargo test --locked` (74 passaram, 0 falharam, 2 ignorados), `python3 spec/conferir.py` (204 de 204) e `python3 tools/conferir_site.py`, todos com saída 0.

Limites destas provas:

- O critério 21 e a segunda parte do 4 (certificado certo sem a chave): só pela suíte do projeto. O 21 pede prazo reduzido, que o programa instalado não oferece.
- Os cenários do proxy usaram um script temporário que não está no repositório.
- Critério 2: a raiz errada foi testada com arquivo vazio. Calcular o hash de um bloco fora do filehaul pediria uma biblioteca de BLAKE3.
- Desempenho: a máquina era dividida com outros trabalhos (carga de 7,52 no começo e 4,86 no fim). Os tempos do site vêm de [comparacao.md](comparacao.md), de outra rodada, no commit `7532140`.

## Outras conferências do README

Refeitas agora, todas como o README descreve: `enviar -` colando o bilhete no terminal, Ctrl-C no `receber`, o mesmo bilhete depois de reiniciar, `--novo-bilhete` (o antigo sai 1), `--anunciar`, `--max-tamanho` (saída 3), dois nomes iguais recusados antes de enviar, parada no primeiro arquivo com erro dizendo quais não foram tentados, saída 2 com o receptor fora do ar, bilhete inválido e arquivo que não existe (saída 1, com o que fazer) e `--help`.

## Prints e vídeo

Já existiam e não foram regravados. Vêm de `tools/midia.py`, que grava o binário de release num pty, com arquivos de bytes aleatórios: [envio](../site/midia/envio.png), [queda](../site/midia/queda.png), [retomada](../site/midia/retomada.png), [conferido](../site/midia/conferido.png), [recusa de nome hostil](../site/midia/recusa.png), [comparação](../site/midia/comparacao.png) e [vídeo de 40 s](../site/midia/demo.mp4). O texto é a saída real do programa; a moldura com nome e bandeira é desenhada por cima. O print da comparação mostra a rodada do commit `6beb9e7`.

Os prints foram olhados um a um, e o vídeo por quadros a cada 5 s. O formato e as mensagens batem com o que o programa imprimiu nesta validação, e nenhum traz caminho ou usuário da máquina.

A página usa o vídeo, `conferido.png` (capa), `queda.png` e `retomada.png`. `envio.png`, `recusa.png` e `comparacao.png` estão em `site/midia/`, mas não aparecem na página.

Página servida em `127.0.0.1` e aberta num Chrome sem janela em 375, 768 e 1440 px, claro e escuro: sem rolagem horizontal, sem arquivo faltando e sem erro no console. O vídeo toca. O botão da sessão gravada para (pelo teclado) e repete (por clique). Sem JavaScript, a sessão aparece inteira.

## Não testado

Linux fora da suíte que roda no CI, duas máquinas, rede com perda ou queda de Wi-Fi, firewall, `receber` escutando em todas as interfaces (o padrão), volume FAT, Rust 1.91, máquina sem Rust instalado, Safari, Firefox e leitor de tela.

## Defeitos da rodada anterior e o que foi feito

Achados no commit `e26b22a`. O 1 e o 2 foram conferidos de novo agora e continuam corrigidos.

### 1. Vazão e tempo restante errados depois de uma retomada: corrigido

A conta somava os blocos que o destino já tinha. Agora só entra o que foi pela rede (`enviados`, em `emissor::Opcoes`); a porcentagem continua contando tudo.

Teste: `vazao_da_retomada_nao_passa_do_limite`, em `tests/cli.rs`, lê a tela de uma retomada com `--limite 32M`. Antes da correção mostrava 323,8 MiB/s e falhava; depois, no máximo 30,4 MiB/s.

Refeito com o binário de release e `--limite 60M`:

| Cenário | Antes | Depois |
| --- | --- | --- |
| 200 MiB, `kill -9` em 50%, repetir | começa em 563,2 MiB/s, termina em 129,5 | começa em 38,1, termina em 55,4 |
| 300 MiB, Ctrl-C em 50%, repetir | começa em 806,7 MiB/s, 164,7 aos 80% | começa em 19,7, 53,4 aos 78% |
| 300 MiB, receptor morto em 50% e de volta, mesmo emissor | não medido | nunca passa de 59,0 |

O primeiro bloco fica fora da conta, então a vazão se aproxima do valor certo por baixo no primeiro segundo. Na gravação do site, a 50 MiB/s, vai de 29,5 a 49,2 MiB/s.

### 2. O README dizia que os dois lados mostram a mesma linha: corrigido

`segundos` difere, porque cada lado mede o próprio tempo. O README agora diz isso, e que o andamento aparece só no terminal da origem. O teste `concluido_e_raiz_iguais_nas_tres_fontes` confere que todos os outros campos são iguais.

### 3. Caminho da máquina do autor em dois documentos: corrigido

`docs/plano.md` e `docs/prototipo/LEIAME.md` usam caminho relativo.
