# filehaul: objetivo

Nome provisório. Licença Apache-2.0 (ferramenta).

## Para quem

- Quem precisa mandar um arquivo grande (ISO, backup, vídeo, dump de banco; de 1 GB a centenas de GB) de uma máquina para outra pelo terminal, sem ter conta SSH no destino e sem passar por serviço de terceiros. As duas máquinas se alcançam por rede: LAN, VPN ou IP com porta aberta.
- Quem quer implementar o mesmo protocolo em outra linguagem: a especificação é aberta, tem versão e vetores de teste.

## O que a pessoa consegue

1. No destino, roda `filehaul receber ~/Downloads` e recebe um bilhete (uma linha de texto). O receptor fica no ar, atendendo um envio depois do outro, até Ctrl-C.
2. Na origem, roda `filehaul enviar <bilhete> video.mkv` e acompanha progresso, vazão e tempo restante.
3. Se a rede cair, a máquina desligar ou ela apertar Ctrl-C, repete o mesmo comando e a transferência continua de onde parou, sem reenviar o que já está íntegro no destino. Vale para vários arquivos no mesmo comando: os que já chegaram são só conferidos, não reenviados nem regravados.
4. Ao final, os dois lados mostram a mesma raiz de integridade, e `filehaul raiz <arquivo>` recalcula a raiz lendo o disco.
5. Ninguém no caminho lê nem altera o arquivo, e quem não tem o bilhete não grava nada no destino. O bilhete é um segredo: `filehaul enviar - video.mkv` o lê da entrada padrão, fora da lista de processos e do histórico do shell.
6. Roda `python3 bench/comparar.py` e vê, na própria máquina, a comparação com `scp` e `rsync`.

## Critérios de aceite

Todos em loopback (`127.0.0.1`, portas 4560 a 4569), em macOS ARM64. "Igual" é `cmp` sem diferença. A evidência de cada um vai para `docs/validacao.md`. A numeração é estável: critério novo ganha número novo, mesmo que fique fora de ordem na seção.

Envio e integridade

1. Um arquivo de 1 GiB enviado com os dois comandos acima chega igual ao original; o emissor sai com código 0; o receptor imprime a linha `concluido` e continua no ar, e um segundo arquivo enviado em seguida, sem reiniciá-lo, também chega igual; a raiz impressa pelo emissor, a impressa pelo receptor e a de `filehaul raiz` sobre o arquivo recebido são iguais.
2. Enquanto a transferência não conclui, o diretório de destino só contém `<nome>.filehaul-parcial`. O nome final só aparece depois que o receptor conferiu a raiz.
3. Se a origem muda de tamanho ou de data de modificação durante o envio, o emissor sai com código diferente de 0 e mensagem que diz isso, e o destino não ganha o arquivo final.

Canal e autorização

4. Com 1 bit do pino trocado no bilhete, o emissor aborta no handshake, sai com código diferente de 0 e nenhum byte de aplicação (nem o token) sai da máquina. O mesmo vale para um servidor que apresenta o certificado certo sem ter a chave privada.
5. Com o token errado, o receptor responde erro, fecha a conexão e não cria nada no destino.
24. `filehaul enviar - ARQUIVO` lê o bilhete da entrada padrão e conclui; o bilhete não aparece nos argumentos do processo (`ps -o args=`).
6. `openssl s_client -tls1_2` contra o receptor falha no handshake; com `-tls1_3 -alpn filehaul/1` o handshake fecha.

Entrada hostil

7. Todo nome marcado como inválido em `spec/vetores/nomes.json` (entre eles `../x`, `/etc/passwd`, `..\x`, `a/b`, nome com NUL, `.zshrc`, `CON`, nome com U+202E e nome de 239 bytes) é recusado sem criar arquivo dentro nem fora do destino. Todo nome marcado como válido, entre eles um de 238 bytes, é aceito e chega ao destino.
8. Com um symlink plantado em `<nome>` ou em `<nome>.filehaul-parcial` apontando para fora do destino, a transferência é recusada e o alvo do symlink fica intacto. Com `<nome>.filehaul-parcial` plantado como hard link de um arquivo de fora, a transferência conclui e o arquivo de fora fica intacto. Com um arquivo de mesmo nome e conteúdo diferente já existente (de outro tamanho ou do mesmo), é recusada com código 3 e o arquivo fica intacto (sem `--sobrescrever`).
9. Quadro com comprimento acima do limite, qualquer quadro que não seja `OLA` de 16 bytes antes de o token conferir, bloco com índice fora da faixa, bloco com hash errado, oferta com tamanho 2^64−1 e oferta com mais de 2^20 blocos (2^50 bytes em blocos de 64 KiB) encerram a conexão com erro. Depois disso o receptor atende uma transferência válida, e a memória residente dele fica abaixo de 300 MiB durante o teste.
23. `filehaul receber` numa pasta de volume sem hard link (imagem exFAT local, criada sem `sudo`) sai com código 1 antes de imprimir o bilhete, com mensagem que diz o motivo e a saída. Com `--sobrescrever`, no mesmo volume, um arquivo chega igual.

Retomada

10. Emissor morto com `kill -9` depois de 30% de 1 GiB (envio limitado a 100 MiB/s): repetir o mesmo comando conclui, o arquivo chega igual e a linha final mostra `reaproveitados` de pelo menos 25% do arquivo.
11. Receptor morto com `kill -9` depois de 30% e reiniciado em até 10 s com o mesmo comando: o emissor, que continuou rodando, reconecta sozinho e conclui; o arquivo chega igual.
12. Um byte alterado no `.filehaul-parcial` entre a queda e a retomada não chega ao arquivo final: a transferência conclui e o arquivo chega igual.
18. `filehaul enviar BILHETE a b c` interrompido com `kill -9` durante `c`: repetir o mesmo comando sai com 0; `a` e `b` saem com `enviados=0` e não são regravados no destino (mesmo inode e mesma data de modificação); `c` retoma e chega igual.
19. Conexão cortada depois de o receptor criar o nome final e antes de o emissor ler `CONCLUIDO`: o envio repetido sai com 0 e `enviados=0`. Com arquivo de mesmo tamanho e conteúdo diferente no destino, continua valendo o critério 8.
20. Parcial maior que o arquivo ofertado (sobra de outro envio com o mesmo nome) e origem de 0 byte sobre um parcial existente: nos dois casos o arquivo final tem o tamanho da origem e é igual a ela.
21. Retomada em que a releitura do parcial demora mais que o prazo de conexão parada (prazo reduzido no teste) conclui na mesma conexão, sem reconectar.
22. Uma conexão que abre uma sessão e para de falar sem fechar o socket não impede o envio seguinte do mesmo arquivo: o emissor espera o receptor soltar a sessão antiga e sai com 0.

Desempenho

13. Arquivo de 2 GiB, mediana de 5 rodadas: a vazão do filehaul com 4 conexões é pelo menos 1,3 vez a do `scp` e 2 vezes a do `rsync` do sistema, com integridade conferida nas três ferramentas. O tempo do filehaul conta até o emissor sair, com o `sync_all` do receptor incluído. Método, versões e números ficam em `docs/comparacao.md`.
14. Interrupção em 50% de 2 GiB, todos limitados a 50 MiB/s: o filehaul conclui a partir da queda em menos tempo que o `scp` leva para reenviar o arquivo inteiro.

Especificação e uso

15. `spec/filehaul-1.md` declara a versão do protocolo, e `cargo test --locked --test vetores` passa lendo `spec/vetores/*.json`. O decodificador de quadros não entra em pânico nem aloca acima do limite com 100 mil entradas pseudoaleatórias.
16. Uma pessoa que só leu o README instala com `cargo install --path . --locked` e transfere um arquivo entre dois terminais sem consultar outra fonte.
17. A CI roda build e testes em `ubuntu-latest` e `macos-latest`. Evidência: execução [51794161236](https://github.com/edsuuu/filehaul/actions/runs/51794161236).

## Fora da v1

- Diretórios, envio recursivo e sincronização por diferença (o papel do `rsync`). Para pastas, empacotar com `tar` antes.
- Atravessar NAT, relay, descoberta na rede local e código curto para ditar por voz.
- Transporte QUIC. A medição que tirou o QUIC da v1 está em `docs/arquitetura.md`.
- Windows. Linux é alvo da v1, mas só a CI o exercita (ver critério 17).
- Compressão, preservação de permissões, datas e atributos estendidos.
- Receptor que busca o arquivo (modo inverso), serviço em segundo plano e interface gráfica.
- Autenticação do emissor por chave própria (mTLS) e bilhete de uso único.

## Limites que ficam escritos no README

- Loopback mede CPU, disco e o custo do protocolo, não a rede. Simular perda e latência no macOS exige `sudo` (`dnctl`), que o time não usa. A comparação entre duas máquinas reais fica para o dono.
- Retomar custa uma leitura do que já foi transferido, nos dois lados, antes de voltar a enviar. Isso inclui os arquivos já concluídos de um comando repetido.
- O receptor fica aberto até Ctrl-C.
- Depois de uma queda de rede sem aviso, o destino leva até 60 s para soltar a sessão antiga; o emissor espera sozinho.
- Bilhete passado como argumento aparece em `ps` e no histórico do shell; `-` no lugar dele o lê da entrada padrão.
- Volume sem hard link (FAT, exFAT) só recebe com `--sobrescrever`, que troca o arquivo de mesmo nome que já existir.
- Nome de arquivo de até 238 bytes; arquivo de até 16 TiB.
- Quem tem o bilhete grava arquivos novos no diretório de destino até o bilhete ser trocado, e consegue fazer o receptor usar cerca de 3 GiB de memória (64 conexões, cada uma com uma sessão no tamanho máximo).
