# filehaul: validação

Validação do produto pronto em 2026-12-23, Apple M2, macOS 27.2.1 arm64, rustc 1.97.1, tudo em `127.0.0.1`.

Resultado: os 24 critérios passaram. Há duas rodadas:

- **Depois da troca de nome**, commit `a10360f`: `qa/validar.sh` inteiro, com saída 0. Cobre todos os critérios, menos o 17. A saída completa está em [evidencias/qa/validar.txt](evidencias/qa/validar.txt), e os números da tabela abaixo são dela, salvo onde está escrito que não.
- **Antes da troca**, com o mesmo código e o nome antigo: a validação à mão, a partir de um clone novo, com os cenários de proxy.

## Como repetir

```sh
sh qa/validar.sh
```

Instala com `cargo install --path . --locked` e confere os critérios com o binário instalado. Pede o OpenSSL do Homebrew no critério 4 e levou perto de 30 minutos.

Nas tabelas, "igual" é `cmp` sem diferença.

## Instalação só pelo README

Rodada anterior à troca de nome. Clone novo, `HOME` vazio e nenhum crate em cache: `cargo install --path . --locked` baixou as dependências, compilou em 1 min 6 s, sem aviso, e saiu com 0. Rust e o compilador C já estavam na máquina.

Em dois terminais (pty), só com os comandos do README: `receber`, `enviar`, `raiz`, Ctrl-C na origem e o mesmo comando de novo. O arquivo de 300 MiB chegou igual nas duas vezes, com a mesma raiz no emissor, no receptor e no `raiz`. A retomada mostrou `enviados=155189248 reaproveitados=159383552`. Com `--limite 60M`, a vazão dela foi de 29,8 a 55,6 MiB/s, sem passar do limite.

O receptor rodou sempre com `--escutar 127.0.0.1`, opção que o README dá para uma máquina só.

## Critérios

| # | Comando ou cenário | Resultado observado | Veredito |
| --- | --- | --- | --- |
| 1 | `receber`, `enviar` de 1 GiB e de um segundo arquivo, `filehaul raiz` | saídas 0, os dois iguais, receptor no ar, a mesma raiz nas três fontes | passou |
| 2 | amostra do destino a cada 0,1 s; `FIM` com raiz errada | 31 amostras só com `c2.bin.filehaul-parcial`; `ERRO` 9 e nenhum nome final | passou |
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
| 13 | `bench/comparar.py`, 2 GiB, 5 rodadas | filehaul 3,27 s (626 MiB/s), scp 15,40 s, rsync 19,71 s: 4,71 vezes o scp e 6,02 vezes o rsync | passou |
| 14 | o mesmo script, corte em 50% a 50 MiB/s | filehaul concluiu em 21,32 s; scp reenviou em 47,31 s | passou |
| 15 | `cargo test --locked --test vetores` | 8 testes passaram, com o das 100 mil entradas; a especificação declara a versão 1.0 | passou |
| 16 | só o README: instalar, `receber`, `enviar`, `raiz`, em dois terminais | arquivo igual e a mesma raiz | passou |
| 17 | CI em Ubuntu e macOS | primeira execução no GitHub: macOS verde e um teste reprovado no Ubuntu, por limite de tempo calibrado só no macOS; corrigido, as duas passaram. Com o nome novo, no commit `eb5c4ba`, as duas passaram | passou |
| 18 | `enviar a b c`, `kill -9` durante `c`, repetir | `a` e `b` com `enviados=0`, mesmo inode e data; `c` retomou, igual | passou |
| 19 | antes da troca de nome, proxy TCP que atrasa a resposta e corta quando o nome final aparece; depois, o mesmo envio | o primeiro envio saiu 2 sem ler `CONCLUIDO`; o repetido saiu 0 com `enviados=0`, mesmo inode e data. Outro conteúdo do mesmo tamanho: saída 3, intacto. O teste `queda_depois_do_nome_final_repete_sem_regravar` também passou, nas duas rodadas | passou |
| 20 | parcial de 20 MiB, origem de 5 MiB e de 0 byte | saída 0, final com o tamanho e o conteúdo da origem | passou |
| 21 | `cargo test --locked --test retomada` | `com_prazo_de_1_segundo_o_sinal_de_vida_segura_a_conexao` passou (cenário `releitura_demorada`) | passou, só pela suíte |
| 22 | antes da troca de nome, proxy que cala a conexão no meio e mantém o socket aberto; depois, o mesmo arquivo direto ao receptor | o segundo emissor avisou, esperou e saiu 0 em 61,2 s, igual, com o prazo padrão de 60 s. O teste de prazo de 1 s também passou, nas duas rodadas | passou |
| 23 | imagem exFAT criada com `hdiutil`, sem `sudo` | saída 1 sem bilhete, com o motivo e a saída; com `--sobrescrever`, igual | passou |
| 24 | `filehaul enviar - ARQUIVO < bilhete.txt` e `ps -o args=` | saída 0, os argumentos não têm o bilhete | passou |

Queda de rede pelo mesmo proxy, antes da troca de nome e fora dos critérios: conexões cortadas aos 80 MiB de 200 MiB e rede de volta em 4 s. O emissor continuou rodando, reconectou e saiu 0, igual, com `reaproveitados=83886080`.

O que a CI roda, executado aqui no macOS com o nome novo: `cargo fmt --check`, `cargo clippy --locked -- -D warnings`, `cargo test --locked` (75 passaram, 0 falharam, 2 ignorados), `python3 spec/conferir.py` (204 de 204) e `python3 tools/conferir_site.py`, todos com saída 0.

Limites destas provas:

- O critério 21 e a segunda parte do 4 (certificado certo sem a chave): só pela suíte do projeto. O 21 pede prazo reduzido, que o programa instalado não oferece.
- Os cenários do proxy usaram um script temporário que não está no repositório.
- Critério 2: a raiz errada foi testada com arquivo vazio. Calcular o hash de um bloco fora do filehaul pediria uma biblioteca de BLAKE3.
- Desempenho: a máquina era dividida com outros trabalhos, com carga de 10,13 no começo e 46,92 no fim. Os tempos do site vêm de [comparacao.md](comparacao.md), medidos antes da troca de nome no commit `7532140`, com a máquina mais livre (10,76 e 15,93). Neles o `rsync` se sai melhor do que nesta rodada. Naquele relatório só o nome e as portas foram trocados.

## Outras conferências do README

Feitas antes da troca de nome, todas como o README descreve: `enviar -` colando o bilhete no terminal, Ctrl-C no `receber`, o mesmo bilhete depois de reiniciar, `--novo-bilhete` (o antigo sai 1), `--anunciar`, `--max-tamanho` (saída 3), dois nomes iguais recusados antes de enviar, parada no primeiro arquivo com erro dizendo quais não foram tentados, saída 2 com o receptor fora do ar, bilhete inválido e arquivo que não existe (saída 1, com o que fazer) e `--help`.

## Prints e vídeo

Regravados com o binário de nome novo por `tools/midia.py`, que roda o programa num pty com 1 GiB de bytes aleatórios: [queda](../site/media/queda.png), [retomada](../site/media/retomada.png), [conferido](../site/media/conferido.png), [recusa de nome hostil](../site/media/recusa.png) e [vídeo de 40 s](../site/media/demo.mp4). O texto é a saída real do programa; a faixa com nome e carimbo e os volumes são desenhados em volta.

Os prints foram olhados um a um, e o vídeo por quadros a cada 3 s: só o nome novo, sem caminho nem usuário da máquina.

## Página

Refeita em 2026-12-25. A rodada final foi `npx playwright test --workers=1`, na pasta `qa/`, num Mac: 333 passaram e nenhum falhou, 111 em cada navegador (Chromium, Firefox e WebKit do Playwright 1.66.1). Imagens em [evidencias/design](evidencias/design/), olhadas uma a uma nas dobras de 320, 375, 768, 1440 e 1920 px.

- Página e design system em 320, 375, 768, 1024, 1440 e 1920 px, claro e escuro, com e sem movimento, e em oito tamanhos entre eles. Sem rolagem lateral, texto cortado, partido ou sobreposto, controle coberto, imagem quebrada, erro no console, texto abaixo de AA nem traço abaixo de 3:1. Alvo de 24 px ou mais, e de 44 px até 767 px.
- Os quatro estados da guia em oito larguras, com a guia sempre da mesma altura.
- A sessão roda uma vez, pausa, continua, para quando a pessoa mexe na guia e repete pelo teclado.
- Copiar o comando com a área de transferência liberada e negada; página sem JavaScript; movimento reduzido.
- Tab em todos os controles da página e do design system, em 375 e 1440 px, claro e escuro: o anel de foco tem 3:1 ou mais sobre o que está pintado em volta. Antes da correção, os oito casos do Chromium falhavam no Copiar, com 1,14:1. No vídeo o teste só confere que o Tab chega.
- Onze estragos plantados no CSS e uma imagem quebrada: a conferência acusa os doze.
- Com `TEXT_FONT=Verdana`, no lugar da fonte do sistema: a suíte inteira nos três navegadores, 333 passaram e nenhum falhou. Há também um teste fixo com a letra 6% mais aberta.
- Primeira dobra em cinza e em cinza invertido, a 480 px, ao lado das 17 dobras de 24/12: nenhuma tem o mesmo esqueleto. Quem comparou foi quem desenhou; a prova por outra pessoa ainda falta.
- O job `page` da CI passou no Ubuntu, com 333 testes: execução [51794161236](https://github.com/edsuuu/filehaul/actions/runs/51794161236), que também passou em Ubuntu e macOS no job `conferir`.

## Não testado

Linux fora da suíte que roda no CI, duas máquinas, rede com perda ou queda de Wi-Fi, firewall, `receber` escutando em todas as interfaces (o padrão), volume FAT, Rust 1.91, máquina sem Rust instalado, o Safari de verdade (só o WebKit do Playwright) e leitor de tela.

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

O primeiro bloco fica fora da conta, então a vazão se aproxima do valor certo por baixo no primeiro segundo. Na gravação do site, a 50 MiB/s, vai de 19,9 a 49,6 MiB/s.

### 2. O README dizia que os dois lados mostram a mesma linha: corrigido

`segundos` difere, porque cada lado mede o próprio tempo. O README agora diz isso, e que o andamento aparece só no terminal da origem. O teste `concluido_e_raiz_iguais_nas_tres_fontes` confere que todos os outros campos são iguais.

### 3. Caminho da máquina do autor em dois documentos: corrigido

`docs/plano.md` e `docs/prototipo/LEIAME.md` usam caminho relativo.
