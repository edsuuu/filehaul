# Segurança

## Como relatar

Não abra issue pública. Use o relato privado do GitHub: aba **Security** do repositório, botão **Report a vulnerability**.

Diga a versão ou o commit, o sistema, os passos para reproduzir e o que um atacante consegue. Não mande bilhete, chave nem arquivo pessoal de verdade: gere outros para o exemplo.

O projeto é mantido sem prazo garantido. Pedimos que a falha não seja divulgada antes da correção.

## Versões

Só a versão mais recente da `main` recebe correção.

## Contra o que o filehaul protege

- Quem escuta ou altera a rede: TLS 1.3, com a impressão do certificado do destino no bilhete.
- Quem alcança a porta sem o bilhete: não grava nada no destino.
- Quem tem o bilhete e age mal: não grava fora da pasta, não segue link simbólico e não sobrescreve sem `--sobrescrever`.

A lista completa está em [docs/arquitetura.md](docs/arquitetura.md), seção Segurança, e em [spec/filehaul-1.md](spec/filehaul-1.md).

## Fora do modelo

Máquina já comprometida, análise de tráfego (tamanho e horário), inundação de rede, atacante local com escrita na pasta de destino e bilhete vazado. Quem tem o bilhete grava arquivos novos até o destino rodar com `--novo-bilhete` e consegue fazer o receptor usar cerca de 3 GiB de memória.

A biblioteca de TLS é a `rustls` com o provedor `aws-lc-rs`. O filehaul em si não passou por auditoria externa.
