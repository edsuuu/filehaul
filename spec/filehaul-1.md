# Protocolo filehaul/1

Versão 1.0 deste documento. Descreve a versão 1 do protocolo, a que se anuncia como `filehaul/1`.

## 1. Escopo

O filehaul/1 leva um arquivo de uma máquina para outra por uma conexão cifrada, com integridade conferida por bloco e retomada pelo conteúdo. Este documento basta para escrever qualquer uma das duas pontas.

Ficam fora: diretórios, permissões e datas de arquivo, compressão, descoberta de máquinas e travessia de NAT.

### Termos

- **DEVE** e **NÃO DEVE** são obrigação. **PODE** é opcional, e o outro lado tem de funcionar com as duas escolhas.
- **Receptor**: escuta, é o servidor TLS e grava o arquivo.
- **Emissor**: conecta, é o cliente TLS e envia o arquivo.
- **Nome final**: o nome do arquivo entregue. **Parcial**: o arquivo em recebimento, `<nome final>.filehaul-parcial`, na mesma pasta.
- **Sessão**: uma tentativa de transferir um arquivo. Tem uma conexão **principal** e zero ou mais conexões **extras**.
- **Conexão caída**: erro de rede ou de TLS, prazo estourado ou fim da conexão no meio de um quadro.
- `‖` é concatenação. KiB, MiB, GiB e TiB são potências de 2. Inteiros são sem sinal e em big-endian.

## 2. Canal

- TCP com TLS 1.3. Nenhuma versão anterior é aceita.
- ALPN `filehaul/1`. Cada lado DEVE encerrar a conexão se ele não for o combinado.
- O receptor apresenta um certificado autoassinado. O emissor DEVE conferir duas coisas: que o BLAKE3 (32 bytes) do certificado em DER é igual ao pino do bilhete, e que a assinatura do handshake (`CertificateVerify`) é válida para a chave desse certificado. Nome, validade e cadeia não são avaliados.
- Sem certificado de cliente, sem 0-RTT e sem retomada de sessão TLS.
- O emissor NÃO DEVE enviar byte de aplicação antes de o handshake terminar com as duas conferências feitas.

## 3. Bilhete

```
filehaul1://<host>:<porta>/<pino: 64 hex><token: 32 hex>
```

- `host`: letras ASCII, algarismos, `.` e `-`; ou um IPv6 na forma textual da RFC 4291, sem zona, entre colchetes.
- `porta`: decimal de 1 a 65535, sem zero à esquerda. Sempre presente.
- `pino`: BLAKE3 do certificado do receptor. `token`: 16 bytes de um gerador criptográfico.
- Só hex em minúsculas. Só existe esta forma: qualquer diferença, inclusive espaço ou quebra de linha, torna o bilhete inválido. Quem lê o bilhete de um arquivo ou da entrada padrão tira a quebra de linha antes.

**O bilhete é um segredo.** Quem o tem grava arquivos no destino até o token ser trocado.

- O programa NÃO DEVE pôr o bilhete nem o token em log ou mensagem de erro.
- O bilhete NÃO DEVE ir em argumento de processo numa máquina compartilhada, porque a lista de processos e o histórico do shell o mostram. O emissor que recebe o bilhete por argumento DEVE oferecer também uma forma que não passe por lá, como a entrada padrão.
- O receptor DEVE ter uma forma de trocar o token. A troca invalida os bilhetes anteriores.

## 4. Quadros

```
tipo u8 | comprimento u32 | corpo
```

`comprimento` conta só o corpo.

| Tipo | Nome | Sentido | Corpo |
|---|---|---|---|
| 0x01 | `OLA` | emissor → receptor | token (16) |
| 0x02 | `OFERTA` | emissor → receptor | tamanho u64, bloco u32, comprimento do nome u16, nome em UTF-8 |
| 0x03 | `ACEITE` | receptor → emissor | sessão (16), blocos_tenho u64 |
| 0x04 | `TENHO` | receptor → emissor | primeiro u64, de 1 a 1024 hashes de 32 bytes |
| 0x05 | `ENTRAR` | emissor → receptor | sessão (16) |
| 0x06 | `BLOCO` | emissor → receptor | índice u64, hash (32), dados |
| 0x07 | `FIM` | emissor → receptor | raiz (32) |
| 0x08 | `CONCLUIDO` | receptor → emissor | raiz (32) |
| 0x09 | `VIVO` | os dois | vazio |
| 0x7F | `ERRO` | os dois | código u16, mensagem em UTF-8 de até 255 bytes |

O corpo ocupa exatamente o que a tabela diz: sobra ou falta de bytes é quadro inválido.

### Limites de leitura

Quem lê DEVE conferir tipo e comprimento contra o limite do momento **antes** de reservar memória ou ler o corpo:

| Momento | Aceita |
|---|---|
| Antes de o token conferir | só `OLA`, com comprimento exatamente 16 |
| Fora da fase de blocos, e sempre no emissor | qualquer tipo menos `BLOCO`, até 65536 bytes |
| Fase de blocos, no receptor | `BLOCO` até o tamanho do bloco mais 40 bytes; os demais até 65536 |

Quadro fora do limite, de tipo desconhecido, malformado ou fora de hora é `ERRO` 7. Há uma exceção: nome que não é UTF-8 válido numa `OFERTA` de resto bem formada é `ERRO` 2. Conexão que acaba no meio de um quadro é conexão caída, sem `ERRO`.

## 5. Sequência

```
conexão principal                         conexão extra
E→R OLA                                   E→R OLA
E→R OFERTA                                E→R ENTRAR
R→E VIVO*, ACEITE, (TENHO | VIVO)*        R→E ACEITE
E→R (BLOCO | VIVO)*                       E→R (BLOCO | VIVO)*
E→R FIM                                   (o emissor fecha)
R→E VIVO*, CONCLUIDO
(os dois fecham)
```

O emissor PODE mandar `OFERTA` ou `ENTRAR` logo depois do `OLA`, sem esperar resposta: o `OLA` aceito não tem resposta.

### Receptor

| Estado | Quadro | O que faz |
|---|---|---|
| Espera o token | `OLA` | Compara o token em tempo constante. Igual: segue. Diferente: `ERRO` 1 |
| Espera o pedido | `OFERTA` | Confere a oferta (seção 6) e o destino (seção 8). Cria a sessão, responde `ACEITE` e `TENHO` |
| | `ENTRAR` | Sessão aberta: responde `ACEITE` com a mesma sessão e `blocos_tenho` 0. Sessão que não existe ou já acabou: `ERRO` 4 |
| Blocos | `BLOCO` | Confere (seção 6) e grava |
| | `VIVO` | Ignora |
| | `FIM`, só na principal | Conclui (seção 8) e responde `CONCLUIDO` |
| Qualquer um depois do token | `ERRO` | Encerra a sessão sem responder. O parcial fica |

O que não está na tabela é `ERRO` 7, inclusive `VIVO` no lugar da `OFERTA` ou do `ENTRAR`.

- O identificador de sessão são 16 bytes de um gerador criptográfico, novos a cada `OFERTA` aceita.
- A sessão acaba quando a conexão principal acaba ou quando qualquer conexão dela termina em `ERRO`. O receptor então fecha todas. Se o `ERRO` nasceu numa extra, ele DEVE mandar o mesmo `ERRO` também na principal.
- Conexão extra que acaba sem `ERRO`, ou que cai, não encerra a sessão.

### Emissor

1. Manda `OLA` e `OFERTA`. Ignora `VIVO` até o `ACEITE`.
2. Lê `TENHO` até somar `blocos_tenho` hashes. DEVE ler todos antes do primeiro `BLOCO`: se os dois lados só escrevem, os dois param.
3. PODE abrir conexões extras com `ENTRAR` e a sessão recebida. Espera o `ACEITE` de cada uma.
4. Manda um `BLOCO` para cada índice que o receptor não declarou ou declarou com hash diferente, em qualquer ordem e por qualquer conexão da sessão. NÃO DEVE mandar bloco declarado com hash igual, nem o mesmo índice duas vezes na sessão.
5. Escreve tudo nas extras e fecha cada uma. Só então manda `FIM` na principal e não envia mais nada.
6. Ignora `VIVO` até o `CONCLUIDO`. O envio só deu certo se o `CONCLUIDO` chegou com a mesma raiz do `FIM`.

Se a origem mudar de tamanho ou de data de modificação durante o envio, o emissor DEVE mandar `ERRO` 11 no lugar do `FIM`.

Entre um quadro e outro, o emissor DEVE verificar, sem bloquear, se chegou `ERRO`. Um `ERRO` recebido vale mais que o erro de escrita que vier depois.

### Sinal de vida e prazos

`VIVO` prova que o outro lado está de pé enquanto trabalha sem ter o que mandar.

- O receptor DEVE enviar `VIVO` a cada 10 s enquanto deve uma resposta: entre `OFERTA` e o último `TENHO`, e entre `FIM` e `CONCLUIDO`.
- O emissor DEVE enviar `VIVO` em toda conexão da sessão que passe 10 s sem mandar quadro, do `ACEITE` até o `FIM` ou até fechar a extra. Isso inclui pausa por limite de taxa e espera pelas extras.
- Leitura: quem espera um quadro considera a conexão caída depois de 60 s sem receber nenhum byte.
- Escrita: conexão caída depois de 60 s sem conseguir escrever nenhum byte.
- O receptor DEVE fechar a conexão que não completou handshake e `OLA` em 10 s, contados desde que ela foi aceita.
- Se o `VIVO` não sai, o lado ocupado DEVE largar o trabalho.

### Entrega do `ERRO`

Fechar um socket com bytes por ler pode virar reset, e o reset apaga o aviso no outro lado. Por isso quem envia `ERRO` DEVE, nesta ordem: escrever o quadro, fechar a escrita (`close_notify` e FIN), descartar o que chegar até o outro lado fechar ou até passar o prazo de leitura, no total, e só então fechar o socket.

O receptor DEVE enviar `ERRO` antes de encerrar por qualquer motivo da seção 10. O emissor DEVE enviá-lo no código 11 e PODE enviá-lo nos demais. Quem recebe `ERRO` para de enviar e fecha. `ERRO` NÃO DEVE ser respondido com `ERRO`.

### Nova tentativa

Conexão caída e `ERRO` 4 são temporários: o emissor PODE recomeçar com uma `OFERTA` em conexão nova, com espera crescente de 1 s até 30 s. Por quanto tempo insistir é escolha dele. Qualquer outro código, inclusive um desconhecido, é definitivo: repetir a mesma oferta NÃO DEVE ser automático.

Depois de uma queda sem aviso, o receptor pode levar 60 s para soltar a sessão antiga. Até lá, a nova `OFERTA` do mesmo nome recebe `ERRO` 4.

## 6. Integridade

- **Bloco**: potência de 2 entre 65536 (64 KiB) e 16777216 (16 MiB). O arquivo é dividido a partir do byte 0, e o último bloco pode ser menor. Número de blocos: `n = ⌈tamanho / bloco⌉`. Arquivo de 0 byte é válido e tem `n = 0`.
- **Limites da oferta**: `n` até 2^20. Com o maior bloco, isso dá 2^44 bytes (16 TiB).
- **Bloco padrão**: 4 MiB, ou a menor potência de 2 acima disso que mantenha `n` em até 2^20. O emissor PODE usar outro bloco válido, mas a raiz muda com o bloco. Quem calcula a raiz de um arquivo solto DEVE usar o padrão.
- **Hash do bloco**: `H_i = BLAKE3(dados do bloco i)`, 32 bytes.
- **Raiz**: `BLAKE3(tamanho u64 ‖ bloco u32 ‖ H_0 ‖ … ‖ H_{n−1})`, 32 bytes. Não é o BLAKE3 do arquivo.

Ao receber `OFERTA`, antes de abrir arquivo ou reservar a tabela de hashes, o receptor DEVE recusar nome inválido (`ERRO` 2), bloco fora da regra (`ERRO` 7) e `n` acima de 2^20 (`ERRO` 5). Ele PODE ter um teto de tamanho menor, também com `ERRO` 5. Se há mais de um defeito, qualquer um dos códigos serve.

Ao receber `BLOCO`, o receptor DEVE conferir, antes de gravar, que o índice é menor que `n`, que os dados têm o comprimento daquele bloco e que o hash deles é o declarado. Se não, `ERRO` 8. Índice repetido na sessão PODE receber `ERRO` 8.

A raiz é soma de verificação, não autenticação. Quem autentica é o TLS.

## 7. Retomada

Não há diário nem estado guardado: o que está no disco é conferido pelo conteúdo. Envio novo e retomada são o mesmo caminho.

- O receptor calcula o hash dos blocos que o parcial contém por inteiro e os declara em `TENHO`. O último bloco do arquivo está inteiro quando o parcial tem o tamanho ofertado.
- `blocos_tenho` é o total de hashes que virá em `TENHO`, e DEVE ser no máximo `n`. Se é 0, nenhum `TENHO` vem.
- Cada `TENHO` declara os blocos seguidos `primeiro`, `primeiro + 1`, e assim por diante. Os quadros vêm em ordem crescente de índice, sem repetir, e nenhum índice passa de `n − 1`. O emissor DEVE tratar o contrário como quadro inválido.
- O receptor PODE declarar menos do que tem. O bloco não declarado é reenviado.
- Bloco estragado, buraco ou origem diferente com o mesmo nome dão hash diferente e são reenviados.

## 8. Destino

### Parcial

O receptor DEVE:

1. gravar só no parcial até a raiz conferir. O nome final não aparece antes disso;
2. abrir o parcial sem seguir link simbólico e usar só arquivo regular;
3. ter exclusividade sobre o parcial, válida também contra outro processo. Quem não a consegue responde `ERRO` 4;
4. conferir, já com a exclusividade, que o nome do parcial ainda aponta para o arquivo aberto. Se não aponta, a sessão anterior concluiu no intervalo, e gravar ali estragaria o arquivo entregue: responde `ERRO` 4;
5. não gravar em parcial que tenha outro nome no disco (hard link). Remove só o nome do parcial e cria outro;
6. cortar o parcial maior que o tamanho ofertado, depois dos itens 3 a 5. Sem isso, a cauda de um envio antigo sobraria no arquivo final.

Em `ERRO` ou conexão caída, o parcial fica.

### Conclusão

No `FIM`, o receptor DEVE, em ordem:

1. esperar todas as extras acabarem, mandando `VIVO`. Ter o hash de todos os blocos não basta: um deles pode ser de um bloco estragado do parcial, com o certo ainda a caminho por uma extra;
2. se falta bloco: `ERRO` 4 quando a sessão teve conexão extra, porque o bloco pode ter se perdido numa que caiu; `ERRO` 10 quando não teve;
3. comparar a raiz calculada com os hashes que conferiu. Diferente: `ERRO` 4 quando a sessão teve conexão extra, pelo mesmo motivo do item 2; `ERRO` 9 quando não teve;
4. conferir que o parcial tem exatamente o tamanho ofertado. Se não: `ERRO` 12;
5. sincronizar o arquivo com o disco;
6. criar o nome final numa operação atômica que falha se ele já existe (`ERRO` 3), remover o nome do parcial e sincronizar a pasta;
7. responder `CONCLUIDO` com a raiz.

Se a pasta não permite o item 6 sem o risco de sobrescrever, o receptor DEVE recusar o destino antes de entregar o bilhete.

### Quando o nome final já existe

| Nome final | Resposta |
|---|---|
| Arquivo regular do tamanho ofertado | Conferência, abaixo |
| Regular de outro tamanho, link simbólico ou outro tipo | `ERRO` 3, antes de qualquer dado |

**Conferência.** Torna a conclusão idempotente: cobre o comando repetido e a queda entre criar o nome final e entregar o `CONCLUIDO`.

- O receptor abre o nome final só para leitura, sem seguir link simbólico, e responde `ACEITE` e `TENHO` como numa retomada, declarando todos os blocos. NÃO DEVE alterar o arquivo.
- `FIM` com a raiz igual recebe `CONCLUIDO`. Nada é gravado. Se sobrou um parcial que é o mesmo arquivo que o nome final, o receptor remove o nome do parcial.
- `BLOCO` quer dizer que o conteúdo é outro: `ERRO` 3.

### Com sobrescrita

O receptor PODE oferecer sobrescrita, desligada por padrão e escolhida só por quem o opera. Com ela:

- se o parcial existe, vale o caminho do parcial, qualquer que seja o tamanho do nome final;
- se o parcial não existe e o nome final é regular do tamanho ofertado, vale a conferência. Um `BLOCO` ali faz o receptor criar o parcial vazio e responder `ERRO` 4. O emissor recomeça e cai no caminho do parcial;
- nos demais casos, cria o parcial;
- o item 6 da conclusão vira a troca atômica do nome final pelo parcial;
- nome final que não é arquivo regular continua recebendo `ERRO` 3.

## 9. Nome

O nome vem da rede e é hostil até prova em contrário. O receptor DEVE recusar com `ERRO` 2 o nome que:

- está vazio, passa de 238 bytes em UTF-8 ou não é UTF-8 válido. O limite são os 255 bytes comuns nos sistemas de arquivos menos os 17 de `.filehaul-parcial`;
- contém `/`, `\`, `:`, `*`, `?`, `"`, `<`, `>` ou `|`;
- contém caractere de controle: U+0000 a U+001F ou U+007F a U+009F;
- contém caractere que engana a leitura: U+061C, U+200B a U+200F, U+2028 a U+202E, U+2060 a U+2069 ou U+FEFF;
- começa com ponto, ou termina com espaço ou ponto;
- termina com `.filehaul-parcial`, sem diferenciar maiúsculas ASCII. Em sistema de arquivos que não as diferencia, `x.FILEHAUL-PARCIAL` é o parcial de `x`;
- tem, antes do primeiro ponto ou no nome todo, `CON`, `PRN`, `AUX`, `NUL`, `COM1` a `COM9` ou `LPT1` a `LPT9`, sem diferenciar maiúsculas ASCII.

O receptor não corrige nem normaliza o nome: aceita ou recusa. O emissor manda só o último componente do caminho e DEVE aplicar a mesma regra antes de conectar.

## 10. Códigos de `ERRO`

| Código | Significado | Temporário |
|---|---|---|
| 1 | Não autorizado: o token não confere | não |
| 2 | Nome inválido | não |
| 3 | Já existe no destino com outro conteúdo | não |
| 4 | Ocupado, ou a sessão não vale mais: recomece com `OFERTA` | **sim** |
| 5 | Grande demais | não |
| 6 | Sem espaço no destino | não |
| 7 | Quadro inválido ou fora de hora | não |
| 8 | Bloco inválido | não |
| 9 | Raiz diferente | não |
| 10 | Incompleto: `FIM` com bloco faltando | não |
| 11 | A origem mudou durante o envio | não |
| 12 | Erro interno, inclusive de disco | não |

O 4 é o único temporário. A mensagem é para pessoas: o programa decide pelo código. Quem mostra a mensagem DEVE antes trocar caracteres de controle e os que enganam a leitura (seção 9), e o mesmo vale para o nome recebido.

## 11. Segurança

- **Passar-se pelo receptor.** Só o pino não basta: o certificado é público para quem conecta. Sem conferir a assinatura do handshake, qualquer um que o copie passa.
- **Quem não tem o bilhete.** Antes do token, o receptor lê no máximo um quadro de 16 bytes de corpo e espera no máximo 10 s. Ele DEVE ter um teto de conexões abertas e PODE fechar as que passam dele sem responder. Para o emissor, isso é conexão caída.
- **Quem tem o bilhete** grava arquivos novos na pasta de destino, mas não sai dela, não segue link e não troca arquivo existente sem a sobrescrita ligada. Não há bilhete de uso único nem identidade de emissor.
- **Memória do receptor.** Cada conexão autorizada usa até um corpo de quadro (tamanho do bloco mais 40 bytes, 16 MiB no máximo). Cada sessão usa uma tabela de 32 bytes por bloco, 32 MiB no máximo. Uma sessão com os dois no máximo passa de 48 MiB, e 64 delas passam de 3 GiB. O receptor PODE limitar as sessões simultâneas e responder `ERRO` 4 às que passam do teto.
- **Disco.** O tamanho ofertado é só uma declaração. O receptor NÃO DEVE reservar esse espaço no aceite.
- **Receptor malicioso.** Recebe só o arquivo oferecido. Mentir em `TENHO` faz com que receba menos.
- **Fora do modelo:** máquina comprometida, análise de tráfego por tamanho e horário, inundação de rede e quem já escreve na pasta de destino por outro caminho.

## 12. Versão

- A versão do protocolo é o número no ALPN (`filehaul/1`) e no prefixo do bilhete (`filehaul1://`). Os dois mudam juntos. Não há outra negociação.
- Quadro novo, campo novo, limite, regra de nome ou cálculo de hash diferente pedem `filehaul/2`.
- Uma revisão deste documento (1.1, 1.2) só esclarece texto, acrescenta vetores ou acrescenta código de `ERRO`. Código desconhecido é definitivo, então quem segue a 1.0 continua funcionando.

## 13. Vetores de teste

Em `vetores/`, JSON em UTF-8. Bytes são texto hex. Inteiro de 64 bits é texto decimal, porque muitos leitores de JSON perdem precisão acima de 2^53. `caso` diz o que o vetor prova.

- **`quadros.json`**
  - `validos`: `hex` é o quadro inteiro e `quadro` são os campos. Ler um dá o outro, nos dois sentidos.
  - `invalidos`: `erro` é o código esperado. Quando o comprimento já reprova, `hex` só traz o cabeçalho: quem tenta ler o corpo falha no vetor.
  - `incompletos`: a conexão acaba no meio do quadro. É conexão caída, sem código.
  - `limite` é o momento da seção 4: `antes_do_token`, `sem_bloco` ou `com_bloco_65536` (fase de blocos com bloco de 65536).
  - `ofertas`: os três campos da `OFERTA` e o `erro` da seção 6, ou `null` se é aceita.
- **`bilhete.json`**: `validos` com os campos, `invalidos` só com o texto.
- **`nomes.json`**: `validos` e `invalidos` pela seção 9. Nome que não é UTF-8 não cabe em JSON e está em `quadros.json`.
- **`raiz.json`**
  - `casos`: o arquivo tem `tamanho` bytes, e o byte na posição `p`, contada de 0, vale `p mod 251`. `hashes` são os `H_i`, `entrada_da_raiz` é o que entra no BLAKE3 e `raiz` é o resultado.
  - `bloco_padrao`: o bloco padrão de cada tamanho, ou `null` se o arquivo passa do limite.

`python3 conferir.py` confere tudo por uma implementação separada, só com a biblioteca padrão, menos o BLAKE3: para `hashes` e `raiz` é preciso uma biblioteca de BLAKE3.
