# filehaul: arquitetura

Stack: Rust 1.97 (stable), um crate só (`filehaul`, biblioteca + binário), threads e E/S bloqueante da biblioteca padrão. Sem runtime assíncrono.

Dependências, com versão exata no `Cargo.toml` e `Cargo.lock` versionado:

| Crate | Versão | Para quê |
|---|---|---|
| `rustls` | 0.23.49, features `aws_lc_rs`, `prefer-post-quantum`, `std` | TLS 1.3. Sem a feature `tls12`: TLS 1.2 nem é compilado |
| `rcgen` | 0.14.12, feature `aws_lc_rs` | Certificado autoassinado do receptor |
| `blake3` | 1.8.9 | Hash de bloco, raiz e pino |
| `subtle` | 2.6.1 | Comparação do token em tempo constante |
| `lexopt` | 0.3.2 | Argumentos da linha de comando |
| `libc` | a que o `Cargo.lock` resolver | Só a constante `O_NOFOLLOW` |

Versões conferidas no crates.io em 2026-12-22.

## Módulos

O domínio não toca rede nem disco. As bordas dependem do domínio, nunca o contrário.

| Arquivo | Camada | Responsabilidade |
|---|---|---|
| `src/quadro.rs` | domínio | Codifica e decodifica quadros. Recusa comprimento acima do limite antes de alocar |
| `src/bilhete.rs` | domínio | Lê e escreve o bilhete |
| `src/nome.rs` | domínio | Decide se um nome recebido é aceitável |
| `src/integridade.rs` | domínio | Número de blocos, hash de bloco, raiz |
| `src/sessao.rs` | domínio do receptor | Estado de uma transferência: hashes conhecidos, bloco aceito ou recusado, pronta para concluir |
| `src/canal.rs` | borda (TLS) | Identidade do receptor, configurações de cliente e servidor, verificador de pino |
| `src/destino.rs` | borda (disco) | Abre o parcial sem seguir symlink, grava bloco, lê o parcial para retomada, finaliza sem sobrescrever |
| `src/receptor.rs` | borda (rede) | Aceita conexões, confere token, aplica limites, entrega quadros à sessão |
| `src/emissor.rs` | borda (rede e disco) | Lê a origem, calcula hashes, decide o que enviar, abre conexões, reconecta |
| `src/main.rs` | borda (CLI) | Argumentos, progresso, mensagens, códigos de saída |
| `src/lib.rs` | — | Expõe os módulos para os testes de integração |

`sessao.rs` usa `destino.rs` pela struct concreta. Não há trait: existe uma implementação só.

Fora de `src/`:

- `spec/filehaul-1.md` e `spec/vetores/*.json`: a especificação. Não cita Rust nem nomes de função.
- `tests/*.rs`: um arquivo por assunto (`ponta_a_ponta`, `vetores`, `hostil`, `retomada`, `paralelo`, `cli`).
- `bench/comparar.py`: comparação com `scp` e `rsync`, só biblioteca padrão do Python.

## Linha de comando

```
filehaul receber DIR [--escutar IP:PORTA] [--anunciar HOST[:PORTA]] [--novo-bilhete]
                  [--sobrescrever] [--max-tamanho N]
filehaul enviar BILHETE|- ARQUIVO... [--conexoes N] [--limite TAXA] [--nome NOME] [--espera SEGUNDOS]
filehaul raiz ARQUIVO
```

- `receber` escuta em `0.0.0.0:4210` por padrão e imprime o bilhete com o IP da interface da rota padrão. `--anunciar` troca o endereço que vai no bilhete (porta redirecionada, nome de DNS).
- Antes de escutar, `receber` confere que a pasta aceita hard link: cria e remove dois nomes `.filehaul-teste-<aleatório>`. Se não aceita (FAT, exFAT), sai com 1 sem imprimir o bilhete, e a mensagem aponta `--sobrescrever` ou outro destino. Com `--sobrescrever` a conferência não roda.
- `receber` fica no ar até Ctrl-C ou SIGTERM, atende um envio depois do outro e imprime no stdout uma linha `concluido` por arquivo. Não instala tratador de sinal: o processo morre com o sinal, o parcial fica e é conferido pelo conteúdo na volta.
- `enviar` usa 4 conexões por padrão. `--limite` aceita `50M`, `1G`. `--espera` é quanto tempo sem progresso o emissor insiste antes de desistir (padrão 300 s). Progresso é bloco entregue ou já conferido no destino, `TENHO` ou `VIVO` recebido. A conta recomeça quando cai uma tentativa que progrediu.
- `-` no lugar do bilhete lê o bilhete da primeira linha da entrada padrão. Como argumento, o bilhete fica visível em `ps` e no histórico do shell.
- Com vários arquivos, `enviar` manda um por vez, na ordem dada: cada `ARQUIVO` é uma `OFERTA` em conexões novas. Para no primeiro que falhar, diz qual falhou e quais não foram tentados, e sai com o código desse erro. `--nome` só vale com um arquivo.
- Progresso em uma linha no stderr, só quando o stderr é terminal. Cor só com terminal e sem `NO_COLOR`.
- Última linha no stdout, formato estável para scripts e testes:
  `concluido nome=<nome> bytes=<n> enviados=<n> reaproveitados=<n> segundos=<s> raiz=<hex>`
- Códigos de saída do `enviar`: 0 concluído (todos os arquivos); 1 erro de uso ou local; 2 rede desistiu (dá para retomar); 3 recusado pelo outro lado. O `receber` só sai sozinho com 1, quando não consegue começar.
- Mensagens e ajuda em português.

Identidade do receptor (chave, certificado e token) em `~/.config/filehaul/identidade`, modo 0600. `FILEHAUL_HOME` troca a pasta; os testes sempre usam uma temporária. O bilhete é o mesmo entre execuções até `--novo-bilhete`.

## Protocolo (resumo; a norma é `spec/filehaul-1.md`)

### Canal

- TCP, TLS 1.3 apenas, ALPN `filehaul/1`. A versão do protocolo é a do ALPN.
- O receptor é o servidor TLS, com certificado autoassinado. O emissor não avalia nome, validade nem cadeia. Ele exige duas coisas: BLAKE3 do certificado em DER igual ao pino do bilhete, e a assinatura do handshake (CertificateVerify) válida para a chave desse certificado.
- Sem certificado de cliente, sem 0-RTT, sem retomada de sessão TLS.
- Troca de chaves híbrida pós-quântica (X25519MLKEM768) quando os dois lados suportam; é o padrão do `rustls` com `prefer-post-quantum`.

### Bilhete

`filehaul1://<host>:<porta>/<pino: 64 hex><token: 32 hex>`

Pino: BLAKE3 (32 bytes) do certificado. Token: 16 bytes aleatórios do gerador do provedor criptográfico. IPv6 entre colchetes.

### Quadros

`tipo u8 | comprimento u32 | corpo`. Inteiros em big-endian. Corpo de `BLOCO` até `bloco + 40` bytes; dos demais, até 64 KiB. Antes de o token conferir, o único quadro aceito é `OLA` com corpo de exatamente 16 bytes: qualquer outro tipo ou comprimento fecha a conexão sem alocar.

| Tipo | Nome | Sentido | Corpo |
|---|---|---|---|
| 0x01 | `OLA` | emissor → receptor | token (16) |
| 0x02 | `OFERTA` | emissor → receptor | tamanho u64, bloco u32, nome (u16 + UTF-8) |
| 0x03 | `ACEITE` | receptor → emissor | sessão (16), blocos_tenho u64 |
| 0x04 | `TENHO` | receptor → emissor | primeiro u64, até 1024 hashes de 32 bytes |
| 0x05 | `ENTRAR` | emissor → receptor | sessão (16) |
| 0x06 | `BLOCO` | emissor → receptor | índice u64, hash (32), dados |
| 0x07 | `FIM` | emissor → receptor | raiz (32) |
| 0x08 | `CONCLUIDO` | receptor → emissor | raiz (32) |
| 0x09 | `VIVO` | os dois | vazio |
| 0x7F | `ERRO` | os dois | código u16, mensagem UTF-8 até 255 bytes |

Códigos de `ERRO`: 1 não autorizado, 2 nome inválido, 3 já existe, 4 ocupado ou sessão que não vale mais, recomece com `OFERTA` (o único temporário), 5 grande demais, 6 sem espaço, 7 quadro inválido, 8 bloco inválido, 9 raiz diferente, 10 incompleto, 11 origem mudou, 12 interno.

### Sequência

```
conexão principal                         conexões extras (N−1)
E→R OLA                                   E→R OLA
E→R OFERTA                                E→R ENTRAR
R→E VIVO*, ACEITE, TENHO*                 R→E ACEITE
E→R (BLOCO | VIVO)*                       E→R (BLOCO | VIVO)*
E→R FIM                                   (fecha)
R→E VIVO*, CONCLUIDO
```

### Sinal de vida, prazos e entrega do `ERRO`

- `VIVO` tem corpo vazio e é ignorado por quem recebe. Só prova que o outro lado está de pé enquanto ele trabalha sem ter o que mandar.
- O receptor envia `VIVO` a cada 10 s enquanto deve uma resposta: entre `OFERTA` e `ACEITE` (relendo o parcial ou o arquivo final) e entre `FIM` e `CONCLUIDO` (esperando blocos pendentes e em `sync_all`).
- O emissor envia `VIVO` em toda conexão aberta que ficar 10 s sem mandar quadro: enquanto lê blocos que o receptor já tem e, na principal, enquanto espera as extras terminarem.
- Quem espera um quadro tem prazo de leitura de 60 s. Toda escrita tem prazo de 60 s: o emissor só escreve durante os blocos, e sem prazo de escrita ele não percebe a rede sumida. Prazo estourado é conexão caída.
- Se o `VIVO` não sai, o lado ocupado larga o trabalho: o receptor para de ler o parcial de quem já foi embora.
- `VIVO` antes de `OFERTA` ou `ENTRAR` aceitos é `ERRO` 7.
- Quem envia `ERRO` fecha a escrita e descarta o que chegar até o outro lado fechar ou o prazo de leitura estourar; só então fecha o socket. Fechar antes pode trocar o `ERRO` por um reset de conexão. O emissor, entre um quadro e outro, confere sem bloquear se chegou quadro; um `ERRO` recebido vale mais que o erro de escrita que vier depois.
- Os prazos (60 s e 10 s) são campos de `emissor::Opcoes` e `receptor::Opcoes`, sem opção na CLI. Os testes chamam a biblioteca no mesmo processo com prazos menores e com `atraso_teste`, uma espera artificial por bloco lido do disco e, no receptor, também antes de concluir; é zero fora dos testes.

### Integridade

- Bloco: potência de 2 entre 64 KiB e 16 MiB, escolhida pelo emissor: 4 MiB, ou a menor potência de 2 acima disso que mantenha o arquivo em até 2^20 blocos. O último bloco pode ser menor.
- Hash do bloco `i`: `H_i = BLAKE3(dados do bloco i)`.
- Raiz: `BLAKE3(tamanho u64 ‖ bloco u32 ‖ H_0 ‖ … ‖ H_{n−1})`.
- A raiz é uma soma de verificação, não autenticação. Quem autentica é o TLS.
- Limites da `OFERTA`: até 2^20 blocos e até 2^44 bytes (16 TiB, que é 2^20 blocos de 16 MiB). Fora disso, `ERRO` 5 antes de abrir qualquer arquivo. Com isso a tabela de hashes de uma sessão não passa de 32 MiB, nem com parcial esparso. `--max-tamanho` baixa o teto de bytes no receptor. Arquivo de 0 byte é válido: zero blocos.

### Retomada

Não existe diário nem arquivo de estado. O que está no disco é conferido pelo conteúdo.

1. Ao receber `OFERTA`, com nome e limites conferidos, o receptor abre `<nome>.filehaul-parcial` e obtém a trava exclusiva. Com a trava na mão, se o parcial for maior que o tamanho ofertado, corta com `set_len(tamanho)`: sem isso a cauda de um envio antigo de mesmo nome sobraria no arquivo final, com a raiz conferida. Depois lê os blocos completos que o parcial contém e calcula o hash de cada um, em até quatro threads, enviando `VIVO` enquanto lê.
2. Devolve esses hashes em `TENHO`.
3. O emissor lê a origem inteira de qualquer jeito (precisa de todos os `H_i` para a raiz) e só envia o bloco `i` se o receptor não o declarou ou declarou hash diferente.
4. `FIM` leva a raiz. O receptor calcula a dele com os hashes que conferiu, compara, confere que o tamanho do arquivo é exatamente o ofertado, faz `fsync`, cria o nome final e responde `CONCLUIDO`.

Envio novo, retomada depois de queda do emissor, do receptor ou da rede: é sempre o mesmo caminho, uma sessão nova com `OFERTA`. Um byte estragado no parcial, um buraco deixado por conexões paralelas ou uma origem diferente com o mesmo nome dão hash diferente e o bloco é reenviado.

Conclusão idempotente. Se o nome final já existe como arquivo regular do tamanho ofertado, o receptor não toca nele: abre só para leitura, sem seguir symlink, calcula os hashes e responde `ACEITE` e `TENHO` como numa retomada. `FIM` com a raiz igual recebe `CONCLUIDO` sem nada ser gravado. Um `BLOCO` quer dizer que o conteúdo é outro: recebe `ERRO` 3 e o arquivo fica intacto. Isso cobre o comando repetido com arquivos já concluídos e a queda entre criar o nome final e entregar o `CONCLUIDO`. Sem `--sobrescrever`, nome final de outro tamanho, symlink ou não regular recebe `ERRO` 3 antes de qualquer dado. Se sobrou um parcial que é o mesmo arquivo que o nome final (o receptor morreu entre criar um e remover o outro), o nome do parcial é removido ao concluir.

Com `--sobrescrever`: se o parcial existe, vale o caminho do parcial. Se não existe e o nome final tem o tamanho ofertado, vale a conferência acima; um `BLOCO` nessa conferência faz o receptor criar o parcial vazio e responder `ERRO` 4, e o emissor recomeça sozinho pelo caminho do parcial.

### Nome recebido

O nome é entrada hostil. O receptor recusa (`ERRO` 2) se o nome:

- está vazio ou passa de 238 bytes (os 255 do sistema de arquivos menos os 17 de `.filehaul-parcial`), ou não é UTF-8 válido;
- contém `/`, `\`, NUL, caractere de controle (abaixo de U+0020, U+007F a U+009F) ou um de `: * ? " < > |`;
- contém caractere que engana a leitura: U+061C, U+200B a U+200F, U+2028 a U+202E, U+2060 a U+2069, U+FEFF;
- é `.` ou `..`, começa com `.`, ou termina com espaço ou ponto;
- termina com `.filehaul-parcial`, sem diferenciar maiúsculas;
- é nome reservado do Windows (`CON`, `PRN`, `AUX`, `NUL`, `COM1` a `COM9`, `LPT1` a `LPT9`, com ou sem extensão, sem diferenciar maiúsculas).

O emissor manda só o último componente do caminho e aplica a mesma regra antes de conectar; `--nome` resolve o caso de a origem ter nome recusável.

## Fluxo de dados

Emissor

1. `main` lê o bilhete, confere nome e arquivo.
2. `emissor` abre a conexão principal: TLS com pino, `OLA`, `OFERTA`, lê `ACEITE` e `TENHO`, ignorando os `VIVO` que vierem antes.
3. Abre as conexões extras, nunca mais que uma por bloco. Extra que não abre é dispensada, e as outras mandam tudo. Cada conexão é uma thread: pega o próximo índice de bloco num contador atômico, lê o bloco com `read_at`, calcula o hash, guarda na tabela de hashes e envia `BLOCO` se o receptor não tem. Com `--limite`, cada bloco reserva a vez num relógio comum às conexões. Conexão que falha para as outras, e o envio recomeça do passo 2. Conexão há 10 s sem mandar quadro manda `VIVO`.
4. Quando as threads terminam, confere que tamanho e data de modificação da origem não mudaram, calcula a raiz, envia `FIM` e espera `CONCLUIDO`.
5. Erro de E/S de rede, prazo estourado ou `ERRO` 4: espera (1, 2, 4… até 30 s) e recomeça do passo 2, enquanto `--espera` não estourar. No `ERRO` 4 aparece a mensagem do destino, em geral "o destino ainda segura a sessão anterior deste arquivo", seguida de "tentando de novo em N s". A tabela de hashes fica em memória e vale para a nova tentativa. Origem que mudou entre uma tentativa e outra encerra o envio com 1. Estourou `--espera`: sai com 2 se a última falha foi de rede, com 3 se foi `ERRO` 4.
6. Qualquer outro `ERRO` encerra sem nova tentativa.
7. Com vários arquivos, repete os passos 1 a 6 para cada um, na ordem, e para no primeiro que falhar.

Receptor

1. `receptor` aceita a conexão (uma thread por conexão, teto de 64), fecha o handshake TLS e exige `OLA` com o token em até 10 s, no total: uma thread vigia derruba o socket se o prazo estourar. Até lá só lê um quadro `OLA` de 16 bytes. Conexão que passa do teto é fechada sem resposta.
2. `OFERTA`: `nome` valida e os limites são conferidos. Se o nome final existe, segue a conclusão idempotente ou responde `ERRO` 3. Senão `destino` abre ou cria o parcial (sem seguir symlink, só arquivo regular, só com `nlink == 1`), obtém a trava exclusiva (`ERRO` 4 se outra sessão a segura) e corta o parcial maior que a oferta. `sessao` nasce com os hashes do que já está no disco.
3. `BLOCO`: a thread da conexão confere índice, tamanho e hash, grava com `write_all_at` e registra o hash na sessão.
4. `FIM`: espera as conexões extras acabarem e compara a raiz (faltou bloco ou a raiz não bate: `ERRO` 4 se houve extra, 10 ou 9 se não houve), confere o tamanho do arquivo, `sync_all` no arquivo, cria o nome final com `hard_link` (falha se já existir), remove o parcial, `sync_all` no diretório, responde `CONCLUIDO` e imprime a linha `concluido`. Envia `VIVO` enquanto espera e sincroniza.
5. A sessão acaba quando a conexão principal acaba ou quando uma extra manda ou recebe `ERRO`. As outras conexões conferem isso a cada 200 ms sem dado e se fecham; a trava é solta quando a última sai. O `ERRO` que nasceu numa extra vai também na principal. O receptor continua aceitando conexões.

## Decisões

### Transporte: TCP + TLS 1.3 com conexões paralelas

- Opções: QUIC (`quinn`); TCP + Noise (`snow`); TCP + TLS 1.3 (`rustls`).
- Escolha: TCP + TLS 1.3, 4 conexões por padrão.
- Motivo, QUIC: medição nesta máquina (abaixo). Com `sync_all` dentro do tempo, quatro conexões TLS ficaram em cerca de 2,5 vezes o `scp`; o QUIC, também com `sync_all`, ficou abaixo do `scp` em todas as rodadas e em cerca de um quinto do TCP + TLS. A causa provável é o caminho de UDP do macOS, pacote a pacote; não foi investigada.
- Motivo, Noise: `rustls` e `snow` têm auditoria publicada (Cure53 em 2020; Trail of Bits em 2024). O TLS 1.3 ganha por existir na biblioteca padrão de quase toda linguagem, o que mantém a especificação implementável por terceiros, por ter troca de chaves híbrida pós-quântica pronta e por ser conferível com `openssl s_client`.
- A especificação separa quadros de canal, então outro transporte pode entrar depois sem mudar os quadros.

### Provedor criptográfico: `aws-lc-rs`

- Opções: `ring`; `aws-lc-rs`.
- Escolha: `aws-lc-rs`, o padrão do `rustls`.
- Motivo: o `rustls` 0.23.48 marcou o provedor `ring` como obsoleto por não ter algoritmos pós-quânticos. A vazão medida foi a mesma. Custo: precisa de compilador C para compilar (Xcode Command Line Tools, `build-essential`).

### Autenticação: certificado com pino + token no bilhete

- Opções: contas e chaves no estilo SSH; código curto com PAKE (como o magic-wormhole); pino de certificado + token portador.
- Escolha: pino + token.
- Motivo: PAKE sobre TLS seria composição criptográfica própria. Pino de certificado autoassinado é suportado por qualquer pilha TLS, o que mantém a especificação implementável. O token viaja dentro do TLS, só depois de o pino conferir. Custo: o bilhete é longo e é um segredo.

### Pino sobre o certificado inteiro, com BLAKE3

- Opções: chave pública crua (RFC 7250); SHA-256 do certificado ou da chave; BLAKE3 do certificado.
- Escolha: BLAKE3 do certificado em DER.
- Motivo: chave pública crua não existe em várias pilhas TLS (a do Go, por exemplo). Usar BLAKE3 deixa a especificação com uma função de hash só.

### Retomada por conteúdo, sem diário

- Opções: diário com os blocos gravados; confiar em tamanho e data; conferir o conteúdo do parcial.
- Escolha: conferir o conteúdo.
- Motivo: depois de uma queda de energia o diário pode afirmar um bloco que não chegou ao disco, então ele teria de ser conferido de qualquer forma. Sem diário não há estado para corromper nem ordem de `fsync` para acertar. Custo: reler o parcial ao retomar (o mesmo que `rsync --append-verify` faz).

### Raiz: hash da lista de hashes

- Opções: BLAKE3 real do arquivo, juntando subárvores com a API `hazmat` do crate; hash da lista de hashes de bloco.
- Escolha: hash da lista.
- Motivo: blocos chegam fora de ordem por conexões paralelas. Juntar subárvores exige uma API que as bibliotecas BLAKE3 de outras linguagens não oferecem. Custo: a raiz não bate com `b3sum`; por isso existe `filehaul raiz`.

### Nome final sem sobrescrever

- Opções: `rename` (sobrescreve); checar e depois renomear (corrida); `hard_link` + remover o parcial.
- Escolha: `hard_link`, que falha de forma atômica se o nome existe e não segue symlink.
- Janela entre `hard_link` e remover o parcial: se o receptor morre ali, o nome final e o parcial são o mesmo arquivo, e um envio posterior gravaria por cima do arquivo já entregue, mesmo depois de movido para outra pasta. Por isso o parcial só é usado com `nlink == 1`; se for maior, o receptor remove só o nome do parcial e cria outro. `O_NOFOLLOW` e "só arquivo regular" não cobrem esse caso.
- Limite: FAT e exFAT não têm hard link. Conferido numa imagem exFAT local: `link` devolve "Operation not supported"; trava, `ftruncate`, `fsync` e `rename` funcionam. `receber` confere isso ao iniciar, não depois de transferir o arquivo. `--sobrescrever` usa `rename` e é a saída nesses volumes.

### Receptor fica no ar

- Opções: sair depois do primeiro arquivo; ficar até ser interrompido.
- Escolha: ficar até Ctrl-C.
- Motivo: bilhete estável, vários arquivos num comando e a reconexão do emissor dependem do receptor de pé. Sem tratador de sinal, porque morrer a qualquer momento já é um caso coberto pela retomada.

### Sinal de vida no protocolo

- Opções: prazo de conexão parada maior; `TENHO` enviado em fluxo durante a leitura; quadro `VIVO`.
- Escolha: `VIVO` a cada 10 s, prazo de 60 s.
- Motivo: reler um parcial de 200 GB leva de minutos a dezenas de minutos, e nesse tempo o receptor não tem o que mandar. Prazo maior só troca o tamanho de arquivo em que a retomada quebra. `TENHO` em fluxo cobre a releitura, mas não o emissor pulando blocos nem o `sync_all` do `FIM`; uma regra só cobre as três fases.

### Sessão presa: `ERRO` 4 temporário

- Opções: a nova `OFERTA` de mesmo nome derruba a sessão antiga; `ERRO` 4 temporário, com nova tentativa do emissor.
- Escolha: `ERRO` 4 temporário.
- Motivo: depois de uma queda sem FIN nem RST a thread antiga do receptor segura a trava até o prazo de leitura estourar, no máximo 60 s, bem dentro do `--espera` padrão. Derrubar a sessão antiga pede parar as threads dela e esperar que terminem antes de reler o parcial, e deixa quem tem o bilhete derrubar o envio de outra pessoa.

### Arquivo que já chegou: conferir em vez de recusar

- Opções: recusar sempre que o nome existe; confiar em nome e tamanho; conferir o conteúdo.
- Escolha: conferir o conteúdo e concluir sem gravar quando a raiz é igual.
- Motivo: sem isso, repetir um comando com três arquivos para no primeiro, e uma queda logo depois de criar o nome final vira "recusado" num envio que deu certo. Custo: reler o arquivo nos dois lados.

### Threads, sem runtime assíncrono

- Opções: `tokio`; threads.
- Escolha: uma thread por conexão, teto de 64 no receptor.
- Motivo: são poucas conexões de vida longa e o gargalo é CPU e disco. Menos dependências e menos tempo de compilação.

### Espaço em disco

- Opções: consultar espaço livre antes (`statvfs`, pede outra dependência); tratar o erro na gravação.
- Escolha: tratar `ENOSPC` na gravação com `ERRO` 6 e manter o parcial. O parcial não é pré-alocado, então um tamanho declarado absurdo não ocupa disco. `--max-tamanho` limita o que o receptor aceita.

## Protótipo (descartado; fontes em `docs/prototipo/`)

Pergunta: o transporte escolhido é mais rápido que o `scp` nesta máquina, e o QUIC é melhor ou pior?

Comando: `docs/prototipo/medir.sh <pasta temporária> <pasta dos binários>`. Arquivo de 2 GiB aleatório, loopback, macOS 27.2.1 ARM64, 8 núcleos, máquina dividida com outros times (carga 3 a 5). Bloco de 4 MiB com hash BLAKE3 conferido no destino, SHA-256 do arquivo recebido igual ao da origem em todas as rodadas.

O `sync_all` não entrou igual nas medições. Em `src/bin/tcp.rs` o servidor responde "ok" dentro de cada thread e só sincroniza depois dos joins, fora do tempo que o cliente mede. Em `src/bin/quic.rs` o `sync_all` vem antes do "ok". As linhas de TCP estão sem `sync_all` no tempo; a de QUIC, com. `scp` e `rsync` não fazem `fsync` por padrão.

| Transporte | Vazão (MiB/s) |
|---|---|
| TCP + TLS 1.3 (`rustls` 0.23.49), 1 conexão, sem `sync_all` no tempo | 730 a 950 |
| TCP + TLS 1.3, 2 conexões, sem `sync_all` no tempo | 1380 a 1570 |
| TCP + TLS 1.3, 4 conexões, sem `sync_all` no tempo | 1640 a 2280 |
| TCP + TLS 1.3, 8 conexões, sem `sync_all` no tempo | 2250 a 2270 |
| QUIC (`quinn` 0.11.12, 1 fluxo, janelas ampliadas), com `sync_all` no tempo | 161 a 193 |
| `scp` (OpenSSH 10.5, SFTP) | 450 a 780 |
| `scp -O` (protocolo antigo) | 730 a 900 |
| `rsync` do macOS (openrsync, protocolo 29) | 241 a 320 |

Remedição na revisão do plano, com o `sync_all` antes do "ok", como o produto fará: 5 rodadas de 2 GiB, 4 conexões, sob `vez pesado 3`. TCP + TLS: 736 a 1074 MiB/s, mediana 961. `scp` na mesma sessão: 319 a 559, mediana 384. A variante do `tcp.rs` usada nessa remedição não está no repositório, então o número vale como indicação: cerca de 2,5 vezes o `scp`. A escolha de TCP + TLS se mantém e o critério 13 (1,3 vez) segue alcançável.

Nenhum número desta seção vai para o README nem para o site. Lá só entram os de `docs/comparacao.md`, medidos com o produto.

Também conferido no protótipo:

- Pino errado: o cliente aborta com erro do verificador.
- `openssl s_client -tls1_2` recebe alerta 70 (versão de protocolo); com `-tls1_3 -alpn filehaul/1` fecha o handshake.
- `sshd` sem privilégio em `127.0.0.1`, com chaves temporárias, aceita `scp` e `rsync`. É assim que a comparação roda sem mexer no macOS:

```
/usr/sbin/sshd -D -e -f /dev/null -p 4567 -o ListenAddress=127.0.0.1 \
  -h $T/host -o AuthorizedKeysFile=$T/authorized_keys -o UsePAM=no -o StrictModes=no \
  -o PidFile=none -o PasswordAuthentication=no -o KbdInteractiveAuthentication=no \
  -o "Subsystem=sftp /usr/libexec/sftp-server"
```

Não medido: rede com perda ou latência, Linux, disco lento, arquivo maior que a memória. O QUIC foi medido com o caminho de UDP padrão do `quinn`.

## Segurança

Contra quem a v1 protege

| Atacante | O que tenta | O que impede |
|---|---|---|
| Na rede, passivo | Ler o arquivo | TLS 1.3 |
| Na rede, ativo | Passar-se pelo receptor, alterar dados | Pino do certificado e assinatura do handshake; AEAD do TLS |
| Sem bilhete, alcança a porta | Gravar no destino, derrubar o receptor | Token em tempo constante; teto de conexões; prazo de 10 s até o `OLA`; antes do token só passa um quadro `OLA` de 16 bytes |
| Emissor com bilhete, malicioso | Gravar fora do destino, sobrescrever, encher a memória | Regra de nome; `O_NOFOLLOW`; só arquivo regular; `hard_link` sem sobrescrever; parcial só com `nlink == 1`; até 2^20 blocos por oferta; `--max-tamanho` |
| Outro usuário na máquina do emissor | Copiar o bilhete de `ps` ou do histórico do shell | `filehaul enviar -` lê o bilhete da entrada padrão; `--novo-bilhete` invalida o anterior |
| Receptor malicioso | Obter mais que o arquivo oferecido | O emissor só lê o arquivo que a pessoa indicou; mentir em `TENHO` só faz o receptor receber menos |

Fora do modelo: máquina comprometida, análise de tráfego (tamanho e horário), inundação de rede, atacante local com escrita no diretório de destino, vazamento do bilhete (quem tem o bilhete grava arquivos novos até `--novo-bilhete`).

Teto de memória do receptor: antes do token, 16 bytes por conexão; depois, um corpo de quadro por conexão (bloco + 40 bytes, até 16 MiB) e 32 bytes por bloco por sessão (até 32 MiB). Um emissor com bilhete que abra as 64 conexões, cada uma com uma oferta de 2^20 blocos de 16 MiB, leva o receptor a cerca de 3 GiB (medido na T2: 49 MiB por conexão). Esse teto não foi reduzido na v1 e fica escrito na especificação, que permite limitar as sessões simultâneas com `ERRO` 4; o critério 9 mede os casos do teste.

Regras para quem implementa

- O verificador de pino nunca devolve "assinatura válida" sem chamar a verificação do provedor. Há teste com servidor que apresenta o certificado certo e a chave errada.
- O token só é enviado depois do handshake concluído.
- Nenhum comprimento vindo da rede vira alocação antes de passar pelo limite. Antes do token, o limite é o `OLA` de 16 bytes.
- Nada que vem da rede vai para o terminal sem trocar caracteres de controle (a mensagem de `ERRO` e o nome).
- A chave privada e o token ficam em arquivo 0600 e nunca aparecem em log. O bilhete não entra em mensagem de erro, e a CLI aceita `-` para lê-lo da entrada padrão.

## Falhas

| Falha | Comportamento |
|---|---|
| Rede cai | Emissor reconecta com espera crescente até `--espera`; depois sai com 2. Receptor encerra a sessão quando o prazo de 60 s estoura e mantém o parcial. Até lá a nova `OFERTA` do mesmo nome recebe `ERRO` 4 e o emissor tenta de novo |
| Emissor morre | Parcial fica. Repetir o comando retoma |
| Receptor morre | Emissor entra em reconexão. Receptor reiniciado confere o parcial pelo conteúdo |
| Queda de energia no destino | Igual a receptor morto. Bloco que não chegou ao disco dá hash diferente e é reenviado |
| Disco cheio | `ERRO` 6, parcial mantido, emissor sai com 3 |
| Origem muda durante o envio | Emissor envia `ERRO` 11, sai com 1; parcial mantido |
| Nome já existe, mesmo tamanho | Conferência: raiz igual conclui sem gravar; `BLOCO` recebe `ERRO` 3 e o arquivo fica intacto |
| Nome já existe, outro tamanho | `ERRO` 3 antes de qualquer dado |
| Vários arquivos, um falha | O comando para nele e sai com o código desse erro; os anteriores ficam concluídos |
| Dois emissores, mesmo nome | O segundo recebe `ERRO` 4 e tenta de novo até `--espera`. Se o primeiro concluir antes, o segundo cai na conferência do arquivo final |
| Bloco com hash errado | `ERRO` 8, sessão encerrada, parcial mantido |
| Conexão extra cai | O emissor para as outras e recomeça como em rede caída. Se ele insistir no `FIM`, o receptor responde `ERRO` 4 |
| Conexão parada | Leitura e escrita com prazo de 60 s; a conexão cai e segue o caminho de rede caída. Quem está lendo disco ou em `sync_all` manda `VIVO` a cada 10 s e não estoura o prazo do outro |
| Parcial maior que a oferta | Cortado para o tamanho ofertado ao aceitar a `OFERTA` |
| Receptor morre entre criar o nome final e remover o parcial | O envio repetido cai na conferência e conclui. O parcial de `nlink` 2 é removido pelo nome, nunca gravado |
| Volume sem hard link | `receber` recusa ao iniciar e aponta `--sobrescrever` |
| Parcial abandonado | Fica até a pessoa apagar. O README diz isso |

## Direção visual

O produto é uma linha de comando; a tela é o terminal e a página em `site/`. Identidade: transporte de carga, em marinho, amarelo e branco neutro (pedido do dono). A página é a guia de remessa do próprio arquivo, com o título dentro: remetente, destinatário, conteúdo, peso, viagens, lacre e um canhoto com o comando. Os números dos cinco campos são o índice da página. O que ainda não aconteceu fica tracejado. O estado da transferência é um carimbo:

| Carimbo | A guia |
|---|---|
| Enviando | O traço da primeira viagem anda, amarelo, e a agulha da balança sobe |
| Interrompido | A primeira viagem termina num X |
| Retomando | A segunda viagem, marinho, sai do ponto em que a primeira caiu |
| Conferido | O carimbo cai e o lacre, desenhado a partir da raiz, aparece inteiro |

Terminal

- Uma linha de progresso no stderr, sem cor e sem sequência `ESC`. Sem terminal no stderr, nenhuma sequência de controle.

Página (`site/`, HTML, CSS e JavaScript próprios, sem build e sem requisição externa)

- Os tokens estão no começo de `site/style.css`, e `docs/design-system.html` mostra cada um e cada componente.
- Título em Big Shoulders 800 (SIL OFL 1.1, em `site/fonts/`); texto na fonte do sistema; terminal e nomes em monoespaçada.
- Cor de texto só nos pares listados em `tools/conferir_site.py`, todos com 4,5:1 ou mais nos temas claro e escuro.
- Tudo alcançável por teclado, foco visível. `prefers-reduced-motion` e página sem JavaScript mostram a sessão gravada inteira, sem animação.
- `qa/page.spec.ts` abre a página e o design system no Chromium, no Firefox e no WebKit.
- A saída do terminal na página é texto real, selecionável, escrito por `tools/midia.py` a partir de uma execução gravada.
