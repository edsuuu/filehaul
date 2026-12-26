# filehaul: decisões

> **Nota de 26/12/2026.** Cada entrada vale para a data dela. O que elas dizem não ter rodado por falta de publicação já rodou: CI em Linux e macOS ([51794161236](https://github.com/edsuuu/filehaul/actions/runs/51794161236)) e Pages ([51794161316](https://github.com/edsuuu/filehaul/actions/runs/51794161316)). O estado atual está em [validacao.md](validacao.md).

Registro em ordem de data. Quem decide algo fora do plano escreve aqui: data, decisão, motivo e o que foi executado para sustentar.

## 2026-12-22, planejamento

- Transporte TCP + TLS 1.3 com 4 conexões; QUIC e Noise ficam fora. Medido com o protótipo em `docs/prototipo/` (tabela em `docs/arquitetura.md`): TCP + TLS com 4 conexões entre 1640 e 2280 MiB/s, `scp` entre 450 e 900, QUIC entre 161 e 193, `rsync` do macOS entre 241 e 320. Corrigido na revisão do plano, abaixo: o número de TCP não inclui `sync_all` no tempo medido e o de QUIC inclui.
- Provedor `aws-lc-rs`: o `rustls` 0.23.48 marcou o `ring` como obsoleto (aviso do compilador ao usar `rustls::crypto::ring::default_provider`). Compilou nesta máquina em 36 s com 2 jobs e deu a mesma vazão.
- Retomada por conteúdo, sem diário. Não prototipada; o custo de reler o parcial será medido na T5.
- Comparação com `scp` e `rsync` usa `sshd` sem privilégio em porta local. Executado: `ssh`, `scp` e `rsync` funcionaram contra ele.
- `openssl s_client -tls1_2` contra o servidor do protótipo: alerta 70. Com `-tls1_3 -alpn filehaul/1`: handshake fechado.
- Mídia do site por renderização fora da tela. Executado: Chrome `--headless=new --screenshot` gerou PNG de uma página local sob `vez tela 1`. Gravação por pty e montagem do vídeo com `ffmpeg` não foram testadas.
- Não testado no planejamento: Linux, rede com perda ou latência, arquivo maior que a memória, volume FAT ou exFAT.
- Não consultado: disponibilidade do nome no crates.io (fica com o dono).

## 2026-12-22, revisão do plano

O plano foi reprovado com 13 pontos. Todos foram conferidos e todos procedem: nenhum foi rejeitado por inteiro. Onde havia duas saídas, a descartada está abaixo, com o motivo. As correções estão em `docs/objetivo.md`, `docs/arquitetura.md` e `docs/plano.md`.

Executado para conferir (pasta temporária em APFS, macOS 27.2):

- `pwrite` de 500 bytes no início de um arquivo de 900: o tamanho continua 900. A cauda antiga fica.
- Nome de 238 bytes mais `.filehaul-parcial` abre; de 239 dá "File name too long".
- Hard link do parcial, `rename` do outro nome para outra pasta e `pwrite` no parcial: o arquivo movido muda de conteúdo; `nlink` do parcial é 2.
- Imagem exFAT criada com `hdiutil create -fs ExFAT` e montada com `attach -nobrowse -mountpoint`, sem `sudo`: `link` devolve "Operation not supported" (errno 45). `flock`, `pwrite`, `ftruncate`, `fsync` do arquivo e do diretório e `rename` por cima de arquivo existente funcionam.
- `docs/prototipo/src/bin/tcp.rs`: o "ok" sai na linha 41, dentro da thread; o `sync_all` está na linha 48, depois dos joins. Em `quic.rs` o `sync_all` (linha 43) vem antes do "ok" (linha 45).

Conferido só por leitura dos documentos, porque ainda não há código do produto: prazo de 60 s contra a releitura do parcial, `ERRO` 4 depois de queda sem aviso, comando repetido com arquivo já concluído, critério 1 contra o receptor que fica no ar, T3 e T4 em paralelo, limites de memória, bilhete em argumento.

Decisões, pelo número do ponto na revisão:

1. Parcial maior que a oferta: corte com `set_len` depois da trava e conferência do tamanho antes de finalizar. Casos na T1 (parcial plantado) e na T4 (parcial maior e origem de 0 byte, com `cmp`). Critério 20.
2. Prazo contra retomada: quadro `VIVO` a cada 10 s nas três fases em que um lado trabalha calado, prazo de escrita de 60 s e `VIVO` contando como progresso. Descartado: `TENHO` em fluxo, porque só cobre a releitura do parcial e deixaria o emissor pulando blocos e o `sync_all` do `FIM` com outra regra. Descartado: variável de ambiente ou opção escondida para reduzir o prazo nos testes; os prazos são campos de `Opcoes` e o teste chama a biblioteca, então o binário não ganha botão que afrouxa prazo. Critério 21.
3. Reconexão recusada como ocupado: `ERRO` 4 vira temporário e o emissor tenta de novo dentro de `--espera`. Descartado: a nova `OFERTA` derrubar a sessão antiga, porque pede parar e esperar as threads dela antes de reler o parcial e deixa quem tem o bilhete derrubar o envio de outra pessoa; a espera tem teto de 60 s. Critério 22.
4. Comando repetido: conclusão idempotente pela conferência do arquivo final. Com vários arquivos, o comando para no primeiro erro. Descartado: seguir com os demais e sair com o pior código, porque a falha mais comum é de rede e atinge todos, e a regra de código de saída ficaria maior. Critérios 18 e 19; o 8 foi reescrito.
5. Receptor: fica no ar até Ctrl-C, sem tratador de sinal. Descartado: opção para sair depois do primeiro arquivo; ninguém pediu. Critério 1 reescrito.
6. Tabela do protótipo: texto corrigido, com o que cada linha inclui. A remedição do revisor entra como indicação, com a ressalva de que o código dela não está no repositório. Descartado: remedir TCP e QUIC do mesmo jeito agora. O protótipo é descartado, o número não vai para README nem site, e a medição que vale é a da T7, com o produto, até o emissor sair.
7. Nome: limite de 238 bytes. Descartado: nome curto do parcial derivado por hash, porque a pessoa deixa de reconhecer o parcial na pasta e o critério 2 perde a leitura direta.
8. Janela do `hard_link`: parcial só com `nlink == 1`. Descartado: `renamex_np` com `RENAME_EXCL` e `renameat2` com `RENAME_NOREPLACE`. São duas chamadas `unsafe` por plataforma, a de Linux não é testável nesta máquina, e volume sem suporte continuaria pedindo a conferência ao iniciar.
9. exFAT: conferência de hard link ao iniciar `receber`. A saída apontada é `--sobrescrever`, porque o `rename` funcionou na imagem exFAT. Critério 23.
10. T3 e T4: em série, e a T4 passa a listar `src/receptor.rs` e `src/destino.rs`.
11. Limites de memória: antes do token, só `OLA` de 16 bytes; oferta de até 2^20 blocos. O exemplo do revisor era 2^24, mas 2^24 hashes de 32 bytes são 512 MiB, acima dos 300 MiB do critério 9; com 2^20 são 32 MiB por sessão. O tamanho máximo cai de 2^60 para 2^44 bytes (16 TiB). Não corrigido: 64 conexões com blocos de 16 MiB somam cerca de 1 GiB para quem tem o bilhete. Fica como risco 11 do plano e como limite no README.
12. Bilhete em argumento: `-` lê da entrada padrão. Descartado: variável de ambiente para o bilhete; `-` resolve e é uma forma só. Critério 24.

Acréscimos que a revisão não pediu, necessários para as correções fecharem:

- Com `--sobrescrever`, um `BLOCO` na conferência do arquivo final cria o parcial vazio e devolve `ERRO` 4; o emissor recomeça pelo parcial. Sem isso, quem recebe em exFAT, onde `--sobrescrever` é obrigatório, voltaria a reenviar os arquivos já concluídos ao repetir o comando.
- Entrega do `ERRO`: quem envia `ERRO` fecha a escrita e descarta o que chegar antes de fechar, e o emissor confere entre quadros se chegou `ERRO`. Sem isso o `ERRO` 3 da conferência pode virar reset de conexão e o emissor sairia com 2 em vez de 3.
- O critério 13 passa a dizer que o tempo do filehaul inclui o `sync_all` do receptor.

Não testado nesta revisão: tudo o que é protocolo novo (`VIVO`, `ERRO` 4 temporário, conferência do arquivo final) existe só no papel. Hard link e `rename` em exFAT no Linux. Queda de rede real sem FIN nem RST.

## 2026-12-22, T1: fio de ponta a ponta

Executado: `cargo test --locked` (9 testes em `ponta_a_ponta`, 12 de unidade) e `cargo clippy --locked --all-targets -- -D warnings`, sem aviso. Quatro defeitos plantados, um por vez, e cada um derrubou o teste certo: assinatura do handshake sempre válida, pino ignorado, parcial sem corte e token ignorado. Com o binário de release, 1 GiB aleatório chegou igual em 2,6 s; `openssl s_client -tls1_2` recebeu alerta 70; `receber` saiu com SIGTERM e o segredo do bilhete foi o mesmo ao reiniciar.

- Corrida que o plano não previa: uma sessão abre o parcial, a anterior conclui e solta a trava, e a nova trava um arquivo que já é o entregue. Cortar ou gravar ali estragaria o arquivo final. `nlink == 1` não pega, porque o nome do parcial já saiu. O receptor confere, com a trava na mão, que o nome do parcial ainda aponta para o mesmo inode; se não, `ERRO` 4. Não há teste que force essa janela.
- O sufixo `.filehaul-parcial` é recusado sem diferenciar maiúsculas. No APFS padrão, `x.FILEHAUL-PARCIAL` é o parcial de `x`: quem enviasse os dois gravaria por cima do primeiro. A T2 leva a regra para a especificação e os vetores.
- Pino errado ou chave errada: `enviar` sai com 1, sem nova tentativa. Não é rede caída (2) nem recusa do destino (3), e repetir não resolve.
- `O_NOFOLLOW`, só arquivo regular, trava exclusiva, token em tempo constante e entrega do `ERRO` (fechar a escrita e descartar) já entraram aqui. Sem os três primeiros, o corte do parcial poderia atingir arquivo de fora; sem a entrega, o `ERRO` 1 podia virar reset, porque o emissor manda `OFERTA` logo depois do `OLA`. A T3 acrescenta `nlink`, limite de conexões, as opções que faltam e os testes hostis.
- `emissor::Opcoes` ganhou `progresso` (bytes resolvidos, num contador atômico), porque a T6 mostra o andamento e só edita `src/main.rs`.
- `conexoes` tem padrão 1 e `espera` é opcional até a T5 e a T4. A recusa de mais de um arquivo fica em `src/main.rs`, onde a T6 fará a repetição.
- `libc` fixada em 0.2.192. As dependências compilam otimizadas também no perfil de teste, para os testes não gastarem o tempo em hash e cifra.
- Limite conhecido até a T4: `--limite` pausa entre blocos de 4 MiB. Abaixo de cerca de 70 KiB/s a pausa passa de 60 s e o receptor derruba a conexão; o `VIVO` do emissor resolve. Não testado.
- Limite conhecido até a T3: o prazo de 10 s até o `OLA` vale por leitura, não no total, e não há teto de conexões.
- Mensagens de uso vindas do `lexopt` e do sistema ainda saem em inglês. Ficam para a T6.

## 2026-12-22, T2: especificação 1.0 e vetores

Executado: a prova da tarefa (8 testes em `vetores`, 204 conferências em `spec/conferir.py`), `cargo test --locked` inteiro e `cargo clippy --locked --all-targets -- -D warnings`. Antes da correção, quatro testes de `vetores` falhavam: raiz ainda vazia, `TENHO` sem hash aceito, U+0080 aceito em nome e reserva de memória acima do limite. Seis defeitos plantados, um por vez, e cada um derrubou o teste certo: `OLA` curto aceito, nome de 242 bytes, 2^20 + 1 blocos, raiz sem o tamanho do bloco, reserva de memória sem teto e mensagem de `ERRO` sem limite.

Defeito da T1 corrigido: `Vec::resize` dobra a capacidade ao crescer, e o corpo de um quadro chegou a reservar 116736 bytes para um teto de 65576. `quadro::ler` agora reserva o tamanho exato.

Conferido antes de fixar regras:

- Sufixo reservado: no APFS desta máquina, com todos os code points de U+0001 a U+10FFFF, as letras de `.filehaul-parcial` só têm como equivalente a maiúscula ASCII, e nenhum caractere é ignorado no nome. Comparar maiúsculas ASCII basta ali. Outros sistemas de arquivos não foram testados.
- Os 21 nomes válidos dos vetores e seus parciais foram criados no APFS sem colisão.
- Memória do receptor: 8 conexões com oferta de 2^20 blocos e bloco de 16 MiB declarado levaram o processo de 4 para 397 MiB, 49 MiB cada. Com 64 dá cerca de 3 GiB (conta, não medição). O "cerca de 1 GiB" do plano esquecia a tabela de hashes; corrigido em `docs/objetivo.md`, `docs/arquitetura.md` e `docs/plano.md`. A especificação permite limitar sessões com `ERRO` 4, então a T3 pode baixar o teto sem mudar o protocolo.

Decisões caras de desfazer depois de publicar:

1. `ENTRAR` com sessão que não existe. Opções: `ERRO` 7; `ERRO` 4. Escolha: 4. A extra pode chegar logo depois de a principal cair, e um código definitivo mataria um envio que só precisa recomeçar.
2. `FIM` com bloco faltando. Opções: sempre 10; confirmação por conexão extra; 4 quando houve extra. Escolha: 4 com extra, 10 sem. O bloco pode ter ficado numa extra que caiu depois de o emissor escrever. Confirmar cada extra pediria outro quadro ou distinguir `close_notify` de queda. Custo: um emissor defeituoso repete até o fim do `--espera`.
3. Nome. Entraram U+0080 a U+009F (o terminal lê U+009B como início de sequência de controle), U+061C (marca de direção que faltava na lista) e U+2028 e U+2029 (separadores de linha). Afrouxar depois é compatível com quem já envia; apertar não é.
4. `TENHO` leva pelo menos 1 hash, em ordem crescente e sem repetir. O emissor lê todos antes do primeiro `BLOCO`: com os dois lados só escrevendo, os dois param até o prazo.
5. Com sobrescrita, só arquivo regular é trocado. Link simbólico e pasta continuam em `ERRO` 3.
6. Inteiro de 64 bits nos vetores é texto decimal, porque leitores de JSON em ponto flutuante erram acima de 2^53.
7. Versão: qualquer mudança nos bytes ou nas regras pede `filehaul/2`. A 1.x só esclarece ou acrescenta código de `ERRO`, que quem não conhece trata como definitivo.

Fora da lista de arquivos da tarefa:

- `Cargo.toml` e `Cargo.lock`: `serde_json` 1.0.157 só para teste. Descartado: escrever um leitor de JSON no teste.
- `src/receptor.rs`: `conferir_oferta` saiu dali para `src/quadro.rs`, sem mudar o que faz, para os vetores de oferta testarem a regra sem rede.

Vetores de raiz: os valores vieram de um BLAKE3 escrito em Python só para gerá-los, fora do repositório, e o crate `blake3` chegou aos mesmos. `spec/conferir.py` refaz a entrada da raiz, mas não o BLAKE3.

O teste de memória das 100 mil entradas mede a capacidade do único buffer que cresce com a rede. Não usa alocador instrumentado, porque ele pede `unsafe`, proibido no crate.

O que a especificação já exige e o programa ainda não faz:

- T3: hard link no parcial, teto de conexões, 10 s no total até o `OLA`, recusa de pasta sem hard link, sobrescrita e não responder `ERRO` com `ERRO` (hoje um `ERRO` no lugar da `OFERTA` recebe `ERRO` 7).
- T4: `TENHO` com conteúdo, conferência do nome final, `VIVO` enviado pelas duas pontas, leitura de `ERRO` entre quadros, `ERRO` 11 e nova tentativa.
- T5: `ENTRAR`, conexões extras e a regra do item 2.

## 2026-12-22, T3: receptor diante de entrada hostil

Executado: a prova da tarefa (7 testes em `hostil`), `cargo test --locked` inteiro e `cargo clippy --locked --all-targets -- -D warnings`. Antes do código, 5 dos 7 testes falhavam; o do teto de conexões passava à toa, porque o prazo do handshake fechava a conexão excedente, e foi corrigido. Dezesseis defeitos plantados, um por vez, derrubaram o teste certo: hard link do parcial ignorado, symlink seguido, sem trava, `rename` no lugar do `hard_link`, nome final sem a segunda conferência, sobrescrita trocando symlink, início sem conferir hard link, arquivo de prova esquecido, `ERRO` sem descarte, prazo do `OLA` só por leitura, sem teto, teto de 63, `ERRO` respondido com `ERRO`, corpo grande antes do token, `--max-tamanho` ignorado e código errado na oferta grande.

Memória do receptor nesse teste: 9 MiB com as 64 conexões abertas antes do token e 10 MiB depois da transferência válida. Com o limite do `OLA` desligado de propósito, passou de 300 MiB.

- Prazo de 10 s até o `OLA`: uma thread por conexão espera o prazo e fecha o socket; ela sai assim que o `OLA` chega. Descartado: embrulhar o socket para recalcular o prazo a cada leitura, porque mudaria o tipo do canal nas duas pontas para resolver só o começo da conexão.
- O descarte depois do `ERRO` passa a respeitar o prazo no total. Antes, cada leitura ganhava o prazo inteiro de novo. O prazo de escrita também passa a 60 s depois do token; tinha ficado nos 10 s do `OLA`.
- Parcial que é symlink, FIFO ou pasta recebe `ERRO` 12 e fica como está. O receptor não apaga o que não criou.
- Com `--sobrescrever`, o nome final é conferido ao abrir e outra vez antes do `rename`. Entre a segunda conferência e o `rename` sobra uma janela: um symlink criado ali seria trocado pelo arquivo, sem ser seguido. Quem cria isso já escreve na pasta, o que está fora do modelo.
- `ENTRAR` recebe sempre `ERRO` 4 até a T5.
- Sessões simultâneas não ganharam limite próprio, embora a especificação permita. Um teto de 16 baixaria os cerca de 3 GiB para 1,5 GiB (conta, não medição), ainda muito, e faria esperar quem envia de várias máquinas. Continua como risco 11.
- Volume cheio testado na imagem exFAT de 24 MiB: `ERRO` 6, parcial mantido e o arquivo entregue antes intacto.
- Alteração fora da lista da tarefa: `tests/ponta_a_ponta.rs` exigia a recusa de `--sobrescrever` e `--max-tamanho`, que agora funcionam.

Limite até a T4: com `--sobrescrever`, repetir o comando reenvia o arquivo inteiro mesmo que ele já esteja no destino, e sem a opção ele recebe `ERRO` 3. A conferência do nome final é daquela tarefa.

Não testado: Linux; FAT; dispositivo ou socket no lugar do parcial; queda do receptor entre `hard_link` e remover o parcial (o estado que ela deixa, parcial com dois nomes, é testado com hard link plantado); a corrida entre abrir e travar.

## 2026-12-23, T4: retomada, sinal de vida e conclusão idempotente

Executado: a prova da tarefa (15 testes em `retomada`, quatro vezes seguidas, com carga da máquina entre 15 e 39), `cargo test --locked` inteiro, `cargo clippy --locked --all-targets -- -D warnings` e `spec/conferir.py`. Antes do código, 13 dos 14 testes de então falhavam. Com o binário de release e 1 GiB a 100 MiB/s:

- `kill -9` no emissor aos 30% e comando repetido: saída 0, `cmp` igual, 327155712 bytes reaproveitados (30%).
- `kill -9` no receptor aos 30%, 5 s fora do ar: o emissor concluiu sozinho, saída 0, `cmp` igual, 322961408 bytes reaproveitados.
- Comando repetido com o arquivo já entregue: `enviados=0`.

Vinte e nove defeitos plantados, um por vez. Vinte e oito derrubaram algum teste. O que sobreviveu, tirar a conferência do tamanho no fim, ganhou o caso que faltava (arquivo aumentado durante a sessão) e passou a ser pego. Dois dos 28 aparecem como teste travado: com o defeito no receptor, o emissor recomeça a cada 1 s sem fim.

Defeito da T1 corrigido em `src/canal.rs`: no `rustls`, a escrita que estoura o prazo ainda espera uma leitura, e o erro só aparece na escrita seguinte. Com prazo de 1 s, a queda era vista em 4,1 s; com 60 s, seriam 4 minutos. As duas pontas agora escrevem sem passar pela leitura.

- `VIVO` do receptor: o trabalho (reler ou concluir) vai para outra thread, e a da conexão manda o sinal. Descartado: mandar entre um bloco e outro, porque o `sync_all` é uma chamada só e pode passar do prazo.
- `VIVO` que não sai durante a conclusão não desfaz nada. O `sync_all` não pode ser interrompido, e o arquivo já chegou inteiro: o nome final é criado, a linha `concluido` sai e o envio repetido só confere.
- `enviados` e `reaproveitados` são os da sessão que concluiu, iguais nas duas pontas. Descartado: somar as tentativas, porque a linha do emissor deixaria de bater com a do receptor. `segundos` é o do comando inteiro.
- `--espera` conta a partir da queda de uma tentativa que progrediu, e não do último quadro. Sem isso, um envio que passou 10 minutos só conferindo blocos desistiria na primeira queda.
- `--limite` passa a valer por bloco. Pela média desde o começo, o tempo gasto conferindo o parcial virava crédito, e a retomada saía sem limite por um bom trecho.
- Origem conferida pelo caminho a cada bloco lido e antes do `FIM`: dispositivo, inode, tamanho e data. Pega também a troca por outro arquivo. Se ela mudou entre duas tentativas, o envio sai com 1; o emissor não recomeça sozinho com a versão nova.
- O arquivo já entregue é sincronizado antes do `CONCLUIDO`, embora nada seja gravado. A queda pode ter vindo antes de a pasta chegar ao disco.
- Depois de travar o parcial, o nome final é conferido de novo. Sem isso, uma sessão que conclui nesse intervalo faria a seguinte reenviar tudo para receber `ERRO` 3 no fim.
- Conferência com o nome final trocado no meio responde `ERRO` 4, porque a raiz conferida seria a de um arquivo que já saiu.
- `emissor::Opcoes` ganhou `avisar`, chamada a cada nova tentativa. O padrão escreve no stderr. A T6 troca a função para não misturar o aviso com a linha de progresso.
- `espera` deixou de ser opcional; o padrão é 300 s.

Fora da lista de arquivos da tarefa: `src/canal.rs` (escrita e entrega do `ERRO`, agora usada pelas duas pontas), `src/main.rs` (uma linha, o tipo de `--espera`), `tests/hostil.rs` (o cliente montado passa a ler `TENHO`), `tests/ponta_a_ponta.rs` (`--espera` não é mais recusada; os envios usam `--espera 0`) e `docs/arquitetura.md` (quatro frases).

Limites conhecidos:

- "Até 60 s para soltar a sessão antiga" vale para a fase de blocos. Se o emissor some sem FIN nem RST enquanto o receptor relê um parcial grande, o `VIVO` ainda entra no buffer do sistema, e a sessão só cai quando o TCP desiste ou a releitura acaba. O README precisa dizer isso.
- Um receptor defeituoso que aceita bloco e responde `ERRO` 4 sempre prende o emissor em tentativas sem fim, porque bloco entregue conta como progresso.
- Erro de leitura em bloco do parcial (setor ruim) é `ERRO` 12, e não um bloco a reenviar. A saída é apagar o parcial.

Não testado: Linux; queda de rede real, sem FIN nem RST (só cliente calado e destino que para de ler, com o socket aberto); receptor morto de verdade entre criar o nome final e remover o parcial (só o estado que isso deixa, com hard link plantado); a sessão que conclui entre conferir o nome final e travar o parcial; `sync_all` lento de verdade (a demora é artificial); queda de energia.

## 2026-12-23, T5: conexões paralelas e vazão

Executado: a prova da tarefa (15 testes em `paralelo`), duas vezes seguidas na versão final, com carga da máquina entre 15 e 37; `cargo test --locked` inteiro, `cargo clippy --locked --all-targets -- -D warnings` e `spec/conferir.py`. Antes do código, os 11 testes de então falhavam. Quatorze defeitos plantados, um por vez: treze derrubaram algum teste. O que sobreviveu, não dar preferência à recusa que veio por uma extra, só atrasa a saída em 1 s quando a principal está de pé; o caso em que a principal cai junto não tem teste.

Defeito da especificação achado pelo teste, corrigido em `spec/filehaul-1.md`: ela mandava concluir quando houvesse hash de todos os blocos. Um bloco estragado do parcial também tem hash. Se o `FIM` chegava à principal antes de a extra entregar o bloco certo, a raiz não batia e o envio saía com `ERRO` 9, que é definitivo. Agora o receptor espera todas as extras fecharem, e raiz diferente numa sessão que teve extra é `ERRO` 4.

Decisões:

- Extra que não abre (teto de conexões do destino, `ERRO` 4, rede) é dispensada sem aviso: nenhum bloco saiu por ela. O envio só fica mais lento.
- Extra que cai depois de aberta encerra a tentativa. Descartado: seguir com as outras, porque o bloco perdido só apareceria no `FIM`, e a releitura do parcial seria a mesma.
- Se só extras caíram, o emissor espera 1 s pelo `ERRO` na principal antes de tratar como rede. A especificação deixa o receptor fechar as extras sem motivo.
- Índice repetido na sessão recebe `ERRO` 8, como a especificação permite. Duas conexões gravando o mesmo bloco deixariam no disco outra coisa que não o hash registrado.
- Na fase de blocos, o prazo do socket do receptor é de 200 ms, e a conta dos 60 s fica no código. É assim que uma conexão percebe que outra encerrou a sessão. Descartado: `shutdown` da leitura no socket da outra conexão, porque o descarte que protege a entrega do `ERRO` deixaria de funcionar. Custo: os 60 s passam a valer por registro do TLS, e uma rede abaixo de cerca de 280 bytes por segundo cai.
- `--limite` reserva a vez de cada bloco num relógio comum. A soma não passa do limite nem no começo, e tempo parado não vira crédito.
- A tabela de hashes do emissor aceita um valor por bloco. Bloco relido com outro hash é origem que mudou, mesmo com tamanho e data iguais.
- A releitura lê 1 MiB por vez, e não um bloco inteiro: com quatro threads e bloco de 16 MiB seriam 64 MiB por sessão.

Custo de reler o parcial, com 1 GiB no cache do sistema, mediana de 5 leituras em três séries, com carga da máquina entre 12 e 20:

| Threads | GiB por segundo |
|---|---|
| 1 | 0,63 a 0,71 |
| 2 | 0,85 a 2,02 |
| 4 (escolhido) | 2,48 a 3,40 (1,23 com carga 37) |
| 8 | 3,32 a 4,14 |

Ficou em 4 para não tomar todos os núcleos de quem recebe. A 2,5 GiB por segundo, 200 GB levam cerca de 75 s (conta, não medição). Com o arquivo fora do cache, quem manda é o disco, e isso não foi medido: esvaziar o cache pede `sudo`.

Vazão de 4 conexões contra 1, com 1 GiB, rodadas alternadas e o `sync_all` do receptor no tempo:

| Rodadas de cada lado | Melhor contra melhor | Mediana contra mediana |
|---|---|---|
| 5 | 1,46 | 1,22 |
| 7 | 1,51 | 1,45 |
| 7 | 1,44 | 1,38 |
| 7 | 1,30 (1,298, reprovou) | 1,65 |
| 7 | 1,41 | 1,46 |
| 7 | 1,56 | 1,43 |
| 10 | 1,55 | 1,81 |
| 10 | 1,43 | 1,28 |

A máquina estava dividida com outros times. O teste começou exigindo 1,3 na mediana de 5 rodadas e reprovou. Passou a comparar a melhor rodada de cada lado, porque a carga alheia só soma tempo, com 10 rodadas. A folga é pequena: o teste ainda pode reprovar com a máquina cheia, e por isso está marcado com `#[ignore]`.

O ganho não chega a 4 vezes em parte por causa do `sync_all`: com 4 conexões ele levou 0,45 a 0,76 s, e com 1 levou cerca de 0,01 s, porque o sistema já tinha escoado os dados. Sincronizar a cada 64, 128 ou 256 MiB foi experimentado, e a diferença ficou dentro do ruído; não entrou.

Fora da lista de arquivos da tarefa: `spec/filehaul-1.md` (os itens 1 e 3 da conclusão), `docs/arquitetura.md`, `tests/retomada.rs` (uma conexão nos testes com receptor montado, 160 blocos na releitura abandonada e 2 s no lugar de 3 s, porque a releitura agora é paralela) e `tests/ponta_a_ponta.rs` (a recusa passa a ser de `--conexoes 17`). `tests/paralelo.rs` usa também a porta 4563, porque o receptor da biblioteca segura a porta até o processo acabar; os arquivos de teste rodam um depois do outro.

Limites conhecidos:

- Um emissor de terceiros que mande a raiz errada numa sessão com extra recebe `ERRO` 4 a cada tentativa, e não `ERRO` 9.
- 16 conexões por envio: quatro envios assim ocupam as 64 vagas do receptor.

Não testado: Linux; mais de um envio paralelo ao mesmo tempo; memória do receptor com 64 conexões na mesma sessão; rede de verdade, onde a vantagem das conexões paralelas pode ser outra; parcial fora do cache.

## 2026-12-23, T6: linha de comando, progresso e README

Executado: a prova da tarefa (7 testes em `cli`), `cargo test --locked` inteiro, `cargo clippy --locked --all-targets -- -D warnings` e `spec/conferir.py`. Antes do código, 6 dos 7 testes falhavam. Com o binário instalado por `cargo install --path . --locked --root <pasta temporária>` e um pty: andamento, Ctrl-C no emissor, receptor derrubado e religado no meio, bilhete colado em `enviar -`, recusa de arquivo existente, porta ocupada e bilhete antigo depois de `--novo-bilhete`. Nenhuma saída teve `ESC`.

- Sem cor em lugar nenhum, então `NO_COLOR` não muda nada. A linha de progresso se apaga com `\r` e espaços, sem sequência `ESC`.
- A linha de progresso não leva o nome do arquivo, para caber em 80 colunas. Entre uma tentativa e outra ela não é redesenhada.
- `filehaul raiz` mostra só o hexadecimal, para comparar direto com o campo `raiz` da linha `concluido`. Lê com uma thread.
- `--nome` com mais de um arquivo é erro de uso.
- Dois arquivos com o mesmo nome no destino, no mesmo comando, são erro de uso antes do primeiro envio. Com `--sobrescrever`, o segundo apagava o primeiro e o comando saía com 0. A comparação ignora maiúsculas (APFS e exFAT) e a forma do acento, NFC ou NFD (APFS), o que pediu a dependência `unicode-normalization`. Em volume que diferencia essas formas a recusa sobra, e o caminho é um comando por arquivo. Comandos separados com o mesmo nome continuam trocando o arquivo, que é o que `--sobrescrever` pede.
- A conferência de que a origem é um arquivo comum acontece também em `main`, antes de abrir: abrir um FIFO travava o comando.
- A dica do que fazer sai numa segunda linha, escolhida pelo código do `ERRO`. A mensagem do receptor não muda no protocolo.
- Fora da lista de arquivos da tarefa: `src/emissor.rs` (a mensagem de bilhete de outro dono ganhou o que fazer) e `src/receptor.rs` (queda do emissor saía como texto em inglês do TLS, com endereço de documentação).

Não testado: Linux; duas máquinas; firewall do macOS; instalação numa máquina sem o projeto já compilado antes; `raiz` de arquivo grande fora do cache; largura de terminal menor que 80 colunas.

## 2026-12-23, T7: comparação com scp e rsync

- `docs/comparacao.md` é escrito pelo próprio script, para nenhum número ser digitado. `--saida` manda o relatório para outro lugar numa rodada de ensaio.
- O corte é `SIGKILL` no emissor (e no `ssh` filho) quando o maior arquivo do destino chega à metade. Descartado: proxy que derruba a rede, porque os limites deixariam de ser os de cada programa. Queda de rede não é medida.
- No `rsync`, a retomada usa `--partial --append`. Só com `--partial`, o openrsync recalcula a diferença contra o pedaço e, num ensaio de 256 MiB a 50 MiB/s, levou 16,8 s contra 4,2 s.
- Para `scp` e `rsync`, o relógio do corte começa depois que o processo antigo para de gravar no destino. Vale a favor deles.
- O script também falha se o filehaul reaproveitar menos de 25% depois do corte ou se alguém ignorar o limite. Sem a primeira conferência, um filehaul sem retomada passaria no critério 14, porque o limitador do `scp` entrega menos que 50 MiB/s.
- O cenário do corte usa o mesmo número de rodadas do arquivo inteiro, e vale a mediana.
- Defeitos plantados com arquivo de 256 MiB, um por vez, todos com saída 1: byte trocado no destino (uma vez para cada ferramenta), parcial apagado antes da retomada, filehaul sem limite, cada um dos três mínimos dos critérios 13 e 14 e porta do `sshd` ocupada.

## 2026-12-23, T8: página, licença, comunidade e CI

Executado: a prova da tarefa; `tools/conferir_site.py` contra dez defeitos plantados em cópia temporária (link e âncora sem destino, imagem sem `alt`, recurso externo no HTML e no CSS, sem `prefers-reduced-motion`, contraste baixo, cor fora dos pares, número que não foi medido e caminho que o repositório não tem), todos pegos; `tools/midia.py` com o binário de release, que gravou a sessão, gerou os PNG e o MP4 de 40 s e o vídeo tocou no Chrome; a página servida em `127.0.0.1:4219` e aberta num Chrome sem janela em 375, 768 e 1440 px, claro e escuro, sem rolagem horizontal e sem erro no console; repetição da sessão, ordem do Tab, movimento reduzido e página sem JavaScript. Imagens em `docs/evidencias/design/`.

Onde o plano foi mudado:

- Direção visual: o laranja da arquitetura saiu. Vale o pedido do dono no `OBJETIVO.md`: marinho, amarelo e branco neutro. A metáfora desta rodada saiu na troca de nome, descrita no fim deste arquivo.
- Fonte de título: Big Shoulders 800. O arquivo WOFF2 (subconjunto latino, pacote do Fontsource) foi copiado de outra compilação que já existia nesta máquina, sem baixar nada; o direito autoral foi lido da tabela de nomes da própria fonte.
- Primeira dobra: o terminal com a sessão gravada, em texto, e os tempos medidos do corte. `tools/midia.py` escreve a sessão dentro de `site/index.html`, entre os marcadores `sessao:inicio` e `sessao:fim`, para a regravação não deixar o texto velho.
- A mídia usa 1 GiB a 50 MiB/s, para o vídeo ficar em 40 s. Os números de desempenho da página vêm só de `docs/comparacao.md`, marcados com `data-medido` e conferidos pelo script.
- Arquivos além da lista da tarefa: `.github/workflows/pages.yml` (sem ele o GitHub Pages não publica a pasta `site/`; envio e publicação em jobs separados), `site/fontes/`, `site/midia/` (primeira mídia, que a T9 regrava), `docs/design-system.html` e `docs/evidencias/design/`.
- A CI roda também `tools/conferir_site.py` e fixa o Rust 1.97.1.
- `tools/midia.py` fala com o Chrome pelo protocolo de depuração nos descritores 3 e 4: uma execução só para todos os quadros, sem porta de rede.

Não testado: a CI e a publicação (o repositório não está no ar, e os links para ele dão 404 até lá); `cargo test` no Linux; Safari e Firefox; leitor de tela; `tools/midia.py` fora do macOS (o caminho do Chrome é o do macOS).

## 2026-12-23, T9: QA, validação e mídia

- `qa/validar.sh` é um script só, em `sh`. Os quadros hostis saem do `openssl s_client` do sistema, sem cliente próprio em outra linguagem.
- O critério 4 usa o `s_server` do OpenSSL do Homebrew: o do macOS (LibreSSL) não escuta só em `127.0.0.1`.
- Instalação com `--root` numa pasta temporária, para o QA não escrever em `~/.cargo/bin`.
- Os critérios 21 e 22 não têm teste com o nome deles: os dois cenários rodam dentro de `com_prazo_de_1_segundo_o_sinal_de_vida_segura_a_conexao`.
- `tools/midia.py` passou a gravar também `envio.png`, `recusa.png` e `comparacao.png`. A comparação mostra o relatório do QA por `grep`, para a gravação não levar mais 15 minutos segurando a vaga de tela. Os três prints novos não entraram na página.
- O defeito da vazão depois da retomada não foi corrigido (o QA devolve ao dev). A mídia foi gravada com ele, porque é o que o produto mostra.

## 2026-12-23, correções da validação final

- `emissor::Opcoes` ganhou `enviados`, só com o que foi pela rede na sessão atual. A vazão e o tempo restante saem dele; a porcentagem continua em `progresso`.
- A conta da vazão começa quando o primeiro bloco sai e não inclui esse bloco, que passa antes de o `--limite` segurar qualquer coisa. Com ele, um envio limitado começaria mostrando mais que o limite. Custo: arquivo de um bloco só, ou os primeiros instantes, mostram a porcentagem sem a vazão.
- O tempo restante supõe que tudo que falta vai pela rede. Se o destino já tiver blocos depois de um buraco, ele começa maior que o real e se corrige.
- O teste lê a tela pelo `script` do sistema, porque o projeto proíbe `unsafe` e uma dependência só para abrir um pty não se paga. A forma do Linux (`script -qec`) não foi testada: não há Linux aqui.

## 2026-12-23, troca de nome para filehaul

O projeto tinha outro nome, e o dono pediu a troca em tudo: "precisa mudar no front, no design, nome do repo tudo". O nome é sempre minúsculo, inclusive em título.

- O protocolo mudou de identificador antes de ter usuário, então continua na versão 1: ALPN `filehaul/1`, bilhete `filehaul1://`, formato `filehaul-identidade-1`, parcial `.filehaul-parcial`, pasta `~/.config/filehaul` e variável `FILEHAUL_HOME`. Quem instalou a versão com o nome antigo precisa gerar outro bilhete, e um parcial antigo não é retomado. Descartado: aceitar os dois nomes, porque o código carregaria o antigo para sempre.
- O sufixo do parcial passou de 14 para 17 bytes. O nome máximo caiu de 241 para 238, para a soma continuar em 255. O teste `nome_maximo_com_o_sufixo_cabe_em_255_bytes` prende essa conta, e os vetores mudaram junto.
- Portas dos testes, da comparação e do QA: de 4560 a 4569, a faixa do projeto. A porta padrão do produto continua 4210.
- Direção visual: transporte de carga. A página é a guia de remessa do arquivo enviado, em duas partes: a primeira traz o que chegou antes da queda, a segunda, o que foi depois. A guia rasga no picote quando a transferência cai e se junta quando ela volta. Volumes, pesos e lacre saem da sessão gravada, escritos por `tools/midia.py`.
- O lacre desenha a raiz do arquivo em barras. É ilustração: nenhum leitor de código o entende, e o hexadecimal fica embaixo.
- Símbolo: quatro barras de código, com as duas últimas fora do alinhamento.
- `site/midia/envio.png` e `comparacao.png` saíram. A página não usava nenhum dos dois.
- `emissor_reparte_os_blocos_e_so_manda_fim_depois_das_extras` falhou uma vez com a máquina em carga 40: as extras acordavam por tempo antes de a principal ficar sem blocos. Agora elas esperam o primeiro `VIVO`.

## 2026-12-25, a guia vira a página

O dono pediu que cada projeto tenha um design próprio, e não o mesmo com outra cor. A primeira dobra daqui era título à esquerda, parágrafo à direita e uma faixa de bloquinhos, igual à de outro projeto.

- A guia de remessa ocupa a dobra, com o título dentro. O parágrafo solto, a grade de volumes e o bloco de terminal saíram. O terminal virou o canhoto, com o comando e um botão de copiar; a sessão inteira, em texto, foi para a seção do vídeo.
- As viagens são dois traços na escala do peso total, e a segunda começa onde a primeira caiu. A posição (`--cut`) sai da gravação, como os pesos e o lacre.
- O índice do alto são os números dos campos, e cada seção leva o número do campo que explica: 1 remetente, uso; 2 destinatário, defesas; 3 conteúdo, retomada; 4 peso, tempos; 5 viagens, vídeo. Por isso as seções mudaram de ordem. Descartado: manter a ordem antiga, porque os números apareceriam como 4, 1, 3, 5, 2. No celular o índice mostra só os números, e o nome fica para o leitor de tela.
- O fundo da página é o amarelo, alternado com faixa marinho e seção clara. A folha é clara nos dois temas, porque é papel.
- O título da guia tem 56 px e os das seções, 48. A etiqueta Para / De passa deles, porque é letra de caixa.
- O carimbo só cai no fim. Antes, o lugar dele, o do lacre e o caminho que falta ficam tracejados.
- A guia não rasga mais na queda: quem mostra a queda é o X. O picote separa só o canhoto.
- A faixa da seção "Só vai o que falta" trocou os 32 quadrinhos por trechos contínuos, na mesma proporção.
- O vídeo e os três prints do terminal são os de antes e ainda mostram os volumes em grade: regravar o vídeo ficou fora do pedido. `tools/midia.py --indice` reescreve a página a partir do `demo.cast`, sem rodar o programa.
- `site/estilo.css`, `site/fontes/` e `site/midia/` passaram a `style.css`, `fonts/` e `media/`, com classes, tokens e JavaScript em inglês. As âncoras continuam em português, porque são endereço. As ferramentas em Python e os nomes de pasta em `docs/` ficaram como estavam.
- `@playwright/test` 1.66.1 entrou só em `qa/`, para o teste de tela que o dono pediu. A página continua sem dependência.
- A faixa do comando declara o próprio destaque, amarelo. O anel de foco fica 2 px fora do botão e, com a tinta da folha, sumia no fundo escuro da faixa. Descartado: uma regra só para o Copiar, porque qualquer outro controle na faixa teria o mesmo defeito.
