# filehaul: comparação com scp e rsync

Gerado por `python3 bench/comparar.py --tamanho 2048M --rodadas 5` em 2026-12-23. Não edite à mão: rode de novo.

## Máquina e versões

- Máquina: Apple M2, 8 núcleos, 24 GB, arm64
- Sistema: macOS 27.2.1
- filehaul: release, commit 1c42867, 4 conexões
- ssh, scp e sshd: OpenSSH_10.5p1, LibreSSL 3.3.6
- rsync: openrsync: protocol version 29, rsync version 2.6.9 compatible
- Cifra negociada pelo ssh: chacha20-poly1305@openssh.com
- Carga média da máquina (1 min) no começo e no fim: 10,13 e 46,92

## Método

- Arquivo de 2048 MiB de bytes aleatórios, origem e destino no mesmo disco, tudo em `127.0.0.1`.
- O receptor do filehaul escuta em 4566. `scp` e `rsync` falam com um `sshd` sem privilégio em 4567, com chaves temporárias e sem ler a configuração ssh de quem roda.
- O tempo vai do início do comando até o emissor sair. No filehaul isso inclui o `sync_all` do receptor.
- As três ferramentas se alternam dentro de cada rodada, com um `sync` do sistema antes de cada envio, fora do tempo.
- Depois de cada envio o arquivo recebido é comparado com a origem por `cmp`.
- `scp` e `rsync` rodam com as opções padrão, sem compressão. No cenário do corte entram as opções de limite e, no `rsync`, as de retomada.

**Sobre o `fsync`:** `scp` e `rsync` não fazem `fsync` por padrão, e o filehaul faz. Quando os dois primeiros saem, o arquivo pode estar só na memória do destino; quando o filehaul sai, o destino já pediu a gravação dele. O tempo do filehaul paga esse passo, e o dos outros não. No macOS, o `sync_all` do Rust pede também o esvaziamento do cache do disco.

## Arquivo inteiro

Mediana de 5 rodadas, sem limite de velocidade.

| Ferramenta | Tempo | Vazão | Menor a maior |
| --- | --- | --- | --- |
| filehaul | 3,27 s | 626 MiB/s | 2,31 a 3,63 s |
| scp | 15,40 s | 133 MiB/s | 12,61 a 26,41 s |
| rsync | 19,71 s | 104 MiB/s | 16,46 a 27,54 s |

## Corte em 50%

Todos limitados a 50 MiB/s, cada um pela própria opção. O emissor e o `ssh` dele levam `SIGKILL` quando o destino chega à metade, e o mesmo comando é repetido. O tempo vai da queda até o fim. Para `scp` e `rsync`, a espera pelo processo antigo parar de gravar no destino ficou fora da conta. O limite de cada programa não é exato: no reenvio, o `scp` andou a 43 MiB/s. Mediana de 5 rodadas.

| Ferramenta | Depois da queda | Tempo até concluir | Menor a maior |
| --- | --- | --- | --- |
| filehaul | reaproveita o parcial (mediana de 1024 MiB) | 21,32 s | 21,10 a 22,52 s |
| scp | não retoma: reenvia o arquivo inteiro | 47,31 s | 44,77 a 85,38 s |
| rsync | `--partial --append` | 30,58 s | 24,84 a 54,34 s |

## Critérios

- Critério 13, scp: a vazão do filehaul foi 4,71 vezes a do scp (mínimo 1,3). Atingido.
- Critério 13, rsync: a vazão do filehaul foi 6,02 vezes a do rsync (mínimo 2,0). Atingido.
- Critério 14: o filehaul concluiu a partir da queda em 21,32 s, e o scp reenviou o arquivo inteiro em 47,31 s. Atingido.

## O que esta medição não cobre

- Rede de verdade. Loopback não tem latência, perda nem banda limitada: mede processador, disco e o custo de cada protocolo. Numa rede mais lenta que isso, a diferença no arquivo inteiro tende a sumir.
- Duas máquinas, Linux, disco lento e arquivo maior que a memória. A origem é lida do cache.
- Queda de rede ou do destino: aqui só o emissor morre, e o sistema fecha a conexão na hora.
- Outras opções. Outra cifra no `ssh` (como AES-GCM), várias cópias em paralelo ou o rsync 3 podem dar outros números.
- Máquina ociosa. Ela era dividida com outros trabalhos, e a carga acima mostra quanto; a faixa entre a menor e a maior rodada dá a ideia do ruído.
