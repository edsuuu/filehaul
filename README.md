# filehaul

Envia um arquivo grande de uma máquina para outra pelo terminal, sem conta SSH no destino e sem serviço de terceiros.

![Guia de remessa de um arquivo de 1 GiB: a primeira viagem parou em 520 MiB e a segunda levou os 504 MiB que faltavam](docs/evidencias/design/fold-light-1440.jpg)

- Canal TLS 1.3, autenticado pelo bilhete que o destino mostra.
- Cada bloco e o arquivo inteiro são conferidos. O nome final só aparece no destino depois da conferência.
- Se a rede cair, a máquina desligar ou você apertar Ctrl-C, repita o mesmo comando: continua de onde parou.

As duas máquinas precisam se alcançar por rede: LAN, VPN ou IP com porta aberta.

Versão curta em inglês: [README.en.md](README.en.md).

## Instalação

Precisa de Rust 1.91 ou mais novo (a compilação foi feita com o 1.97) e de um compilador C: Xcode Command Line Tools no macOS (`xcode-select --install`) ou `build-essential` no Debian e no Ubuntu.

Nas duas máquinas:

```sh
git clone https://github.com/edsuuu/filehaul
cd filehaul
cargo install --path . --locked
```

O programa vai para `~/.cargo/bin`, que precisa estar no `PATH`.

## Uso em dois terminais

No destino, escolha uma pasta que já exista:

```sh
mkdir -p ~/recebidos
filehaul receber ~/recebidos
```

A primeira linha é o bilhete, que começa com `filehaul1://`. Copie a linha inteira.

Na origem:

```sh
filehaul enviar 'filehaul1://...' video.mkv
```

Para testar numa máquina só, rode os dois comandos em dois terminais, com o receptor em `filehaul receber ~/recebidos --escutar 127.0.0.1:4210`.

No terminal da origem aparece o andamento, com vazão e tempo restante. No fim, cada lado mostra uma linha assim:

```
concluido nome=video.mkv bytes=... enviados=... reaproveitados=... segundos=... raiz=...
```

Todos os campos são iguais nos dois lados, menos `segundos`: cada um mede o próprio tempo.

Para conferir depois, `filehaul raiz ~/recebidos/video.mkv`, no destino, lê o arquivo do disco e mostra a mesma raiz.

### O receptor fica aberto

`filehaul receber` atende um envio depois do outro e só para com Ctrl-C (ou SIGTERM). Parar no meio de um envio não perde o que chegou: fica em `video.mkv.filehaul-parcial`.

Por padrão ele escuta na porta 4210 de todas as interfaces, e o bilhete leva o IP da rota padrão. Se o emissor chega por outro endereço (porta redirecionada, VPN, nome de DNS), use `--anunciar HOST` ou `--anunciar HOST:PORTA`. O firewall do destino precisa deixar a porta passar.

## Repetir o comando

Caiu? Rode de novo exatamente o mesmo comando.

- Queda de rede ou receptor reiniciado: o `enviar` que ainda está rodando tenta sozinho, por até 300 segundos sem progresso (`--espera`).
- Ctrl-C ou máquina desligada na origem: repetir o comando confere o que o destino já tem e manda só o resto.
- Vários arquivos: `filehaul enviar 'filehaul1://...' a b c` manda um por vez e para no primeiro erro, dizendo quais não foram tentados. Ao repetir, os que já chegaram são só conferidos (`enviados=0`), sem regravar. Dois arquivos com o mesmo nome no mesmo comando (`2023/backup.tar 2024/backup.tar`, mesmo que mude só a caixa) são recusados antes de enviar: mande um por comando, com `--nome`.
- Se o arquivo de origem mudar durante o envio, o comando para com erro. Repita para mandar a versão nova.

Códigos de saída do `enviar`: 0 concluído; 1 erro de uso ou local; 2 a rede desistiu (dá para retomar); 3 o destino recusou.

`filehaul enviar --help` e `filehaul receber --help` listam as opções (`--conexoes`, `--limite`, `--nome`, `--sobrescrever`, `--max-tamanho`).

## O bilhete é um segredo

O bilhete tem o endereço, a impressão do certificado do destino e um token. Quem tem o bilhete grava arquivos novos na pasta do destino.

Passado como argumento, ele aparece na lista de processos (`ps`) e no histórico do shell. Em máquina compartilhada, use `-` no lugar dele e cole quando o programa pedir:

```sh
filehaul enviar - video.mkv
```

Também dá para ler de um arquivo seu: `filehaul enviar - video.mkv < bilhete.txt`.

O bilhete é o mesmo a cada vez que o receptor sobe. Para trocá-lo, rode `filehaul receber ~/recebidos --novo-bilhete`; o antigo deixa de valer. A identidade (chave e token) fica em `~/.config/filehaul/identidade`, e a variável `FILEHAUL_HOME` troca essa pasta.

## Volume sem hard link (exFAT e FAT)

Pendrive e HD externo formatados em exFAT ou FAT não aceitam hard link, e é com ele que o filehaul garante que nada é sobrescrito. Nesses volumes `receber` para antes de mostrar o bilhete. Você pode escolher outra pasta ou rodar:

```sh
filehaul receber /Volumes/PENDRIVE --sobrescrever
```

Com `--sobrescrever`, um arquivo de mesmo nome que já existir no destino é trocado pelo que chegar.

Sem `--sobrescrever`, em qualquer volume, arquivo de mesmo nome com outro conteúdo faz o envio ser recusado, e o que existe fica como está.

## Limites conhecidos

- Usado e medido em macOS ARM64, em loopback. No Linux, só a suíte de testes roda, no CI (Ubuntu). Rede de verdade (com perda, latência ou queda de Wi-Fi) e firewall não foram testados. FAT não foi testado; o exFAT foi, numa imagem de disco.
- Loopback mede CPU, disco e o custo do protocolo, não a rede.
- Um arquivo por vez. Pastas, sincronização, compressão, permissões e datas ficam de fora: para uma pasta, empacote com `tar`.
- Não atravessa NAT nem descobre máquinas na rede. Windows não é suportado.
- Retomar custa ler de novo, nos dois lados, o que já foi transferido, inclusive os arquivos já concluídos de um comando repetido.
- Depois de uma queda de rede sem aviso, o destino leva até 60 s para soltar a sessão antiga, e o emissor espera sozinho. No Linux, o emissor pode levar perto de três minutos para notar que o destino parou de ler. Se a queda pegar o destino relendo um parcial grande, pode levar mais.
- Rede abaixo de cerca de 280 bytes por segundo cai.
- Nome de arquivo de até 238 bytes; arquivo de até 16 TiB.
- Quem tem o bilhete consegue fazer o receptor usar cerca de 3 GiB de memória (64 conexões, cada uma com uma sessão no tamanho máximo).
- O receptor aceita 64 conexões: quatro envios com `--conexoes 16` ocupam todas.
- Erro de leitura num parcial (setor ruim) interrompe o envio. Apague o `.filehaul-parcial` e repita.

## Mais

- Protocolo, para implementar em outra linguagem: [spec/filehaul-1.md](spec/filehaul-1.md), com vetores de teste em `spec/vetores/`.
- Comparação com `scp` e `rsync`, com método e limites: [docs/comparacao.md](docs/comparacao.md). Para medir na sua máquina: `cargo build --release --locked && python3 bench/comparar.py`.
- Como é por dentro: [docs/arquitetura.md](docs/arquitetura.md).
- A [página](https://edsuuu.github.io/filehaul/), no [celular](docs/evidencias/design/fold-light-375.jpg) e no [tema escuro](docs/evidencias/design/fold-dark-1440.jpg), e o [design system](docs/design-system.html).

Licença Apache-2.0.
