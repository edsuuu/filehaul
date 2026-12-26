#!/bin/sh
# QA do filehaul: instala como o README manda e confere os critérios de docs/objetivo.md com o binário instalado.
#
#   sh qa/validar.sh
#
# Só macOS, com o OpenSSL do Homebrew no critério 4. Usa as portas 4560 a 4569 em 127.0.0.1, uns 6 GiB de disco e perto
# de 20 minutos, quase tudo nos critérios 13 e 14. Sai com 1 se algum critério falhar.
set -u
cd "$(dirname "$0")/.." || exit 1
PROJ=$PWD
T=$(mktemp -d /private/tmp/filehaul-XXXXXX) || exit 1
PIDS=
FALHAS=

limpar() {
    for p in $PIDS; do kill -9 "$p" 2>/dev/null; done
    if [ -d "$T/vol" ] && mount | grep -q " on $T/vol "; then
        hdiutil detach -quiet -force "$T/vol" || return
    fi
    rm -rf "$T"
}
trap limpar EXIT
trap 'exit 130' INT TERM

limpo() { sed -e "s|$T/||g" -e "s|$T|tmp|g" -e "s|$PROJ|.|g" -e "s|$HOME|~|g" -e 's/[0-9a-f]\{96\}/<pino+token>/g'; }
nota() { printf '    %s\n' "$*" | limpo; }
# veredito CRITÉRIO CÓDIGO_DE_SAÍDA descrição
veredito() {
    if [ "$2" -eq 0 ]; then
        printf 'CRITERIO %s PASSOU: %s\n' "$1" "$3"
    else
        printf 'CRITERIO %s FALHOU: %s\n' "$1" "$3"
        FALHAS="$FALHAS $1"
    fi
}
arquivo() { dd if=/dev/urandom of="$1" bs=1048576 count="$2" 2>/dev/null; }
tamanho() { stat -f %z "$1" 2>/dev/null || echo 0; }
campo() { sed -n "s/.* $1=\([^ ]*\).*/\1/p"; }

# receber PASTA [opções]: sobe o receptor em 4568 e põe o bilhete em $B e o pid em $RPID.
receber() {
    pasta=$1
    shift
    : >"$T/rec.out"
    filehaul receber "$pasta" --escutar 127.0.0.1:4568 "$@" >"$T/rec.out" 2>>"$T/rec.err" &
    RPID=$!
    PIDS="$PIDS $RPID"
    n=0
    while [ "$(wc -l <"$T/rec.out")" -lt 1 ] && kill -0 "$RPID" 2>/dev/null && [ $n -lt 100 ]; do
        sleep 0.1
        n=$((n + 1))
    done
    B=$(head -n 1 "$T/rec.out")
}
parar() {
    kill -TERM "$RPID" 2>/dev/null
    wait "$RPID" 2>/dev/null
}
# esperar_bytes ARQUIVO BYTES PID
esperar_bytes() {
    while [ "$(tamanho "$1")" -lt "$2" ]; do
        kill -0 "$3" 2>/dev/null || return 1
        sleep 0.05
    done
}

# Cliente hostil: quadros em hexadecimal mandados pelo openssl do sistema.
hex() { printf '%s' "$1" | xxd -p | tr -d '\n'; }
quadro() { printf '%s%08x%s' "$1" $((${#2} / 2)) "$2"; }
ola() { quadro 01 "$(printf '%s' "$B" | tail -c 32)"; }
# oferta TAMANHO_HEX16 NOME_HEX (bloco de 64 KiB)
oferta() { quadro 02 "$1$(printf '00010000%04x' $((${#2} / 2)))$2"; }
ZEROS=0000000000000000000000000000000000000000000000000000000000000000
# hostil HEX: devolve o código do quadro ERRO recebido, ou nada.
hostil() {
    resposta=$(printf '%s' "$1" | xxd -r -p |
        perl -e 'alarm 20; exec @ARGV' openssl s_client -quiet -tls1_3 -alpn filehaul/1 -connect 127.0.0.1:4568 2>/dev/null |
        xxd -p | tr -d '\n')
    perl -e '$r = shift; while ($r =~ s/^(..)(.{8})//) { $t = $1; $c = substr($r, 0, 2 * hex($2), "");
        print hex(substr($c, 0, 4)), "\n" if $t eq "7f" }' "$resposta"
}

echo "== Instalação (README)"
export CARGO_BUILD_JOBS=2
# --root no lugar de ~/.cargo/bin: o QA não escreve fora do projeto e do temporário.
cargo install --path . --locked --root "$T/inst" >"$T/instalar.log" 2>&1
r=$?
tail -n 4 "$T/instalar.log" | limpo
[ $r -eq 0 ] || exit 1
PATH="$T/inst/bin:$PATH"
export FILEHAUL_HOME="$T/casa"
nota "commit $(git rev-parse --short HEAD), $(rustc --version), macOS $(sw_vers -productVersion) $(uname -m)"
mkdir "$T/dados" "$T/destino"
D=$T/destino
cd "$T/dados" || exit 1

echo "== Critério 16: o caminho do README, com HOME temporário"
mkdir "$T/home"
arquivo video.mkv 200
env -u FILEHAUL_HOME HOME="$T/home" sh -c 'mkdir -p ~/recebidos && exec filehaul receber ~/recebidos --escutar 127.0.0.1:4560' >"$T/readme.out" 2>/dev/null &
p=$!
PIDS="$PIDS $p"
sleep 1
env -u FILEHAUL_HOME HOME="$T/home" filehaul enviar "$(head -n 1 "$T/readme.out")" video.mkv >envio.out
r=$?
raiz=$(env -u FILEHAUL_HOME HOME="$T/home" filehaul raiz "$T/home/recebidos/video.mkv")
[ $r -eq 0 ] && cmp -s video.mkv "$T/home/recebidos/video.mkv" && [ "$raiz" = "$(campo raiz <envio.out)" ]
veredito 16 $? "cargo install, receber e enviar entre dois processos; $(cat envio.out)"
kill -TERM $p
wait $p 2>/dev/null

echo "== Critério 1: 1 GiB e um segundo arquivo no mesmo receptor"
receber "$D"
arquivo g1.bin 1024
arquivo segundo.bin 20
filehaul enviar "$B" g1.bin >e1.out
r1=$?
grep -q '^concluido nome=g1.bin ' "$T/rec.out" && kill -0 $RPID
vivo=$?
filehaul enviar "$B" segundo.bin >e2.out
r2=$?
a=$(campo raiz <e1.out)
b=$(grep 'nome=g1.bin ' "$T/rec.out" | campo raiz)
c=$(filehaul raiz "$D/g1.bin")
nota "emissor:  $(cat e1.out)"
nota "receptor: $(grep 'nome=g1.bin ' "$T/rec.out")"
nota "filehaul raiz: $c"
[ $r1 -eq 0 ] && [ $r2 -eq 0 ] && [ $vivo -eq 0 ] && cmp -s g1.bin "$D/g1.bin" && cmp -s segundo.bin "$D/segundo.bin" &&
    [ -n "$a" ] && [ "$a" = "$b" ] && [ "$a" = "$c" ]
veredito 1 $? "saídas $r1 e $r2, cmp igual nos dois, três raízes iguais"
parar

echo "== Critério 2: só o parcial existe até concluir"
rm -f "$D"/*.bin
receber "$D"
arquivo c2.bin 200
filehaul enviar "$B" c2.bin --limite 60M >/dev/null &
p=$!
PIDS="$PIDS $p"
: >vistos
while kill -0 $p 2>/dev/null; do
    ls -A "$D" | tr '\n' ' ' >>vistos
    echo >>vistos
    sleep 0.1
done
wait $p
r=$?
nota "conteúdo visto no destino, por amostra: $(sort vistos | uniq -c | tr -s ' ' | tr '\n' ';')"
# Só o parcial; o nome final só na última amostra, entre o CONCLUIDO e a saída do emissor.
estranhas=$(sed '$d' vistos | grep -vcE '^(c2.bin.filehaul-parcial )?$')
q=$(ola)$(oferta 0000000000000000 "$(hex vazio.bin)")$(quadro 07 $ZEROS)
e=$(hostil "$q")
nota "FIM com raiz errada: ERRO $e; destino: $(ls -A "$D" | tr '\n' ' ')"
[ $r -eq 0 ] && [ "$estranhas" -eq 0 ] && grep -q 'filehaul-parcial' vistos && cmp -s c2.bin "$D/c2.bin" &&
    [ "$e" = 9 ] && [ ! -e "$D/vazio.bin" ]
veredito 2 $? "antes do fim só <nome>.filehaul-parcial; raiz errada não cria o nome final"
parar

echo "== Critério 3: origem muda durante o envio"
receber "$D"
ok=0
for modo in data tamanho; do
    arquivo "c3$modo.bin" 100
    filehaul enviar "$B" "c3$modo.bin" --limite 30M >/dev/null 2>e3.err &
    p=$!
    PIDS="$PIDS $p"
    sleep 1
    if [ $modo = data ]; then touch -t 200001010000 "c3$modo.bin"; else echo mais >>"c3$modo.bin"; fi
    wait $p
    r=$?
    nota "$modo: saída $r, $(tail -n 1 e3.err)"
    { [ $r -ne 0 ] && grep -qi 'mudou' e3.err && [ ! -e "$D/c3$modo.bin" ]; } || ok=1
done
veredito 3 $ok "data e tamanho mudados dão saída diferente de 0, mensagem e nenhum arquivo final"
parar

echo "== Critério 5: token errado"
rm -rf "$T/c5"
mkdir "$T/c5"
receber "$T/c5"
ultimo=$(printf '%s' "$B" | tail -c 1)
if [ "$ultimo" = 0 ]; then troca=1; else troca=0; fi
filehaul enviar "${B%?}$troca" segundo.bin >/dev/null 2>e5.err
r=$?
nota "saída $r, $(head -n 1 e5.err)"
[ $r -eq 3 ] && grep -q 'código 1' e5.err && [ -z "$(ls -A "$T/c5")" ]
veredito 5 $? "receptor responde ERRO 1 e o destino fica vazio"
parar

echo "== Critério 4: pino trocado em 1 bit"
# O s_server faz o papel do receptor com o certificado e a chave dele e grava o que receber de aplicação. Precisa do
# OpenSSL 3 ou mais novo (Homebrew): o LibreSSL do macOS não deixa o s_server escutar só em 127.0.0.1.
OSSL=${OSSL:-/opt/homebrew/opt/openssl@3/bin/openssl}
receber "$D"
parar
sed -n 2p "$FILEHAUL_HOME/identidade" | xxd -r -p | openssl x509 -inform DER -out cert.pem
sed -n 3p "$FILEHAUL_HOME/identidade" | xxd -r -p | openssl pkey -inform DER -out chave.pem
pino=$(printf '%s' "${B##*/}" | cut -c 1-64)
primeiro=$(printf '%s' "$pino" | cut -c 1)
outro=$(printf '%x' $((0x$primeiro ^ 1)))
ruim="filehaul1://127.0.0.1:4569/$outro${pino#?}$(printf '%s' "$B" | tail -c 32)"
bom="filehaul1://127.0.0.1:4569/$pino$(printf '%s' "$B" | tail -c 32)"
ok=0
for caso in certo trocado; do
    if [ $caso = certo ]; then bilhete=$bom; else bilhete=$ruim; fi
    mkfifo entrada.$caso
    "$OSSL" s_server -accept 127.0.0.1:4569 -cert cert.pem -key chave.pem -tls1_3 -alpn filehaul/1 -quiet \
        <entrada.$caso >aplicacao.$caso 2>/dev/null &
    s=$!
    PIDS="$PIDS $s"
    exec 3>entrada.$caso
    sleep 0.5
    filehaul enviar "$bilhete" segundo.bin --espera 0 >/dev/null 2>e4.err &
    p=$!
    PIDS="$PIDS $p"
    sleep 2
    kill $p 2>/dev/null
    wait $p
    r=$?
    kill $s 2>/dev/null
    wait $s 2>/dev/null
    exec 3>&-
    bytes=$(tamanho aplicacao.$caso)
    nota "pino $caso: bytes de aplicação recebidos=$bytes, saída do emissor=$r"
    if [ $caso = certo ]; then
        [ "$bytes" -ge 21 ] || ok=1
    else
        nota "$(head -n 1 e4.err)"
        { [ "$bytes" -eq 0 ] && [ $r -ne 0 ] && grep -q 'nada foi enviado' e4.err; } || ok=1
    fi
done
# Certificado certo sem a chave privada pede um servidor que o openssl não monta.
(cd "$PROJ" && cargo test --locked --test ponta_a_ponta pino_trocado 2>&1) >c4.log
[ $? -eq 0 ] || ok=1
grep -E '^test |^test result' c4.log | grep -v '0 passed' | limpo
veredito 4 $ok "pino trocado: nenhum byte de aplicação; certificado sem a chave: teste pino_trocado_e_chave_errada"

echo "== Critério 24: bilhete pela entrada padrão"
receber "$D"
printf '%s\n' "$B" >bilhete.txt
arquivo c24.bin 100
filehaul enviar - c24.bin --limite 50M <bilhete.txt >e24.out &
p=$!
PIDS="$PIDS $p"
sleep 1
args=$(ps -o args= -p $p)
wait $p
r=$?
nota "ps -o args=: $args"
case $args in *filehaul1* | '') no_ps=1 ;; *) no_ps=0 ;; esac
[ $r -eq 0 ] && [ $no_ps -eq 0 ] && cmp -s c24.bin "$D/c24.bin"
veredito 24 $? "saída $r, o bilhete não aparece nos argumentos"

echo "== Critério 6: versões de TLS"
openssl s_client -tls1_2 -connect 127.0.0.1:4568 </dev/null >tls12.out 2>&1
r12=$?
openssl s_client -tls1_3 -alpn filehaul/1 -connect 127.0.0.1:4568 </dev/null >tls13.out 2>&1
nota "-tls1_2: saída $r12, $(grep -m 1 -o 'alert[a-z ]*' tls12.out)"
nota "-tls1_3: $(grep -m 1 -E 'Protocol *:' tls13.out | tr -s ' '), $(grep -m 1 'ALPN' tls13.out)"
[ $r12 -ne 0 ] && grep -q 'TLSv1.3' tls13.out && grep -q 'ALPN protocol: filehaul/1' tls13.out
veredito 6 $? "1.2 falha no handshake; 1.3 com filehaul/1 fecha"
parar

echo "== Critério 7: nomes de spec/vetores/nomes.json"
mkdir -p "$T/c7/pai/destino"
receber "$T/c7/pai/destino"
nomes() { python3 -c 'import json,sys
for v in json.load(open(sys.argv[1]))[sys.argv[2]]: print(v["nome"].encode().hex() or "-")' "$PROJ/spec/vetores/nomes.json" "$1"; }
total=0
aceitos=0
for n in $(nomes invalidos); do
    [ "$n" = - ] && n=
    total=$((total + 1))
    e=$(hostil "$(ola)$(oferta 0000000000000000 "$n")")
    [ "$e" = 2 ] || {
        aceitos=$((aceitos + 1))
        nota "inválido sem ERRO 2: hex $n respondeu '$e'"
    }
done
sobra=$(find "$T/c7" | wc -l | tr -d ' ')
nota "inválidos: $total, recusados com ERRO 2: $((total - aceitos)); arquivos criados: $((sobra - 3))"
tv=0
cv=0
echo conteudo >pequeno
for n in $(nomes validos); do
    nome=$(printf '%s' "$n" | xxd -r -p)
    tv=$((tv + 1))
    filehaul enviar "$B" pequeno --nome "$nome" >/dev/null 2>e7.err && cmp -s pequeno "$T/c7/pai/destino/$nome" &&
        cv=$((cv + 1)) || nota "válido não chegou: hex $n: $(head -n 1 e7.err)"
done
nota "válidos: $tv, chegaram iguais: $cv"
filehaul enviar "$B" pequeno --nome ../fora 2>e7.err
r=$?
nota "pela linha de comando, --nome ../fora: saída $r, $(head -n 1 e7.err)"
[ $aceitos -eq 0 ] && [ "$sobra" -eq 3 ] && [ $total -gt 40 ] && [ $cv -eq $tv ] && [ $r -ne 0 ]
veredito 7 $? "$total inválidos recusados pelo receptor, $cv de $tv válidos aceitos"
parar

echo "== Critério 8: destino plantado"
C=$T/c8
mkdir -p "$C/destino" "$C/fora"
receber "$C/destino"
ok=0
# envio RESULTADO_ESPERADO NOME
envio() {
    filehaul enviar "$B" segundo.bin --nome "$2" --espera 5 >/dev/null 2>e8.err
    r=$?
    nota "$2: saída $r $(head -n 1 e8.err)"
    [ $r -eq "$1" ] || ok=1
}
for onde in final parcial; do
    echo alvo >"$C/fora/$onde"
    if [ $onde = final ]; then ln -s "$C/fora/$onde" "$C/destino/l_$onde"; else ln -s "$C/fora/$onde" "$C/destino/l_$onde.filehaul-parcial"; fi
    envio 3 "l_$onde"
    [ "$(cat "$C/fora/$onde")" = alvo ] || ok=1
done
echo alvo >"$C/fora/duro"
ln "$C/fora/duro" "$C/destino/h.filehaul-parcial"
envio 0 h
[ "$(cat "$C/fora/duro")" = alvo ] && cmp -s segundo.bin "$C/destino/h" || ok=1
echo outro >"$C/destino/menor"
arquivo "$C/destino/igual_no_tamanho" 20
for n in menor igual_no_tamanho; do
    antes=$(shasum "$C/destino/$n")
    envio 3 $n
    [ "$antes" = "$(shasum "$C/destino/$n")" ] || ok=1
done
veredito 8 $ok "symlinks e arquivos diferentes recusados e intactos; hard link no parcial não toca o arquivo de fora"
parar

echo "== Critério 9: entrada hostil e memória"
mkdir "$T/c9"
/usr/bin/time -l filehaul receber "$T/c9" --escutar 127.0.0.1:4568 >"$T/rec.out" 2>c9.time &
tp=$!
PIDS="$PIDS $tp"
sleep 1
RPID=$(pgrep -P $tp)
PIDS="$PIDS $RPID"
B=$(head -n 1 "$T/rec.out")
ok=0
# caso NOME QUADROS
caso() {
    e=$(hostil "$2")
    nota "$1: ERRO ${e:-nenhum}"
    [ -n "$e" ] || ok=1
}
a=$(hex a)
um=$(oferta 0000000000000001 "$a")
caso "comprimento acima do limite antes do token" 01ffffffff
caso "OFERTA antes do token" "$um"
caso "OLA de 17 bytes" "$(quadro 01 "$(printf '%s' "$B" | tail -c 32)00")"
caso "comprimento acima do limite depois do token" "$(ola)02ffffffff"
caso "bloco com índice fora da faixa" "$(ola)$um$(quadro 06 0000000000000005${ZEROS}00)"
caso "bloco com hash errado" "$(ola)$um$(quadro 06 0000000000000000${ZEROS}00)"
caso "oferta de 2^64-1 bytes" "$(ola)$(oferta ffffffffffffffff "$a")"
caso "oferta de 2^20+1 blocos" "$(ola)$(oferta 0000001000010000 "$a")"
caso "oferta de 2^50 bytes" "$(ola)$(oferta 0004000000000000 "$a")"
filehaul enviar "$B" segundo.bin >/dev/null && cmp -s segundo.bin "$T/c9/segundo.bin"
r=$?
nota "transferência válida depois dos ataques: saída $r"
kill -TERM "$RPID"
wait $tp 2>/dev/null
rss=$(awk '/maximum resident set size/ {print $1}' c9.time)
nota "memória residente máxima do receptor: $((${rss:-0} / 1048576)) MiB"
[ $ok -eq 0 ] && [ $r -eq 0 ] && [ -n "$rss" ] && [ "$rss" -lt $((300 * 1048576)) ]
veredito 9 $? "todo caso hostil termina em ERRO, o receptor segue atendendo e fica abaixo de 300 MiB"

echo "== Critério 23: volume exFAT, sem hard link"
hdiutil create -quiet -size 40m -fs ExFAT -volname filehaulqa "$T/v.dmg" && mkdir "$T/vol" &&
    hdiutil attach -quiet -nobrowse -mountpoint "$T/vol" "$T/v.dmg"
mkdir "$T/vol/destino"
perl -e 'alarm 10; exec @ARGV' filehaul receber "$T/vol/destino" --escutar 127.0.0.1:4568 >c23.out 2>c23.err
r=$?
nota "saída $r, bytes em stdout=$(tamanho c23.out): $(cat c23.err)"
receber "$T/vol/destino" --sobrescrever
arquivo c23.bin 5
filehaul enviar "$B" c23.bin >/dev/null && cmp -s c23.bin "$T/vol/destino/c23.bin"
r2=$?
nota "com --sobrescrever: saída $r2 (envio e cmp)"
parar
[ $r -eq 1 ] && [ "$(tamanho c23.out)" -eq 0 ] && grep -q 'hard link' c23.err && grep -q -- '--sobrescrever' c23.err &&
    [ $r2 -eq 0 ]
veredito 23 $? "recusa antes do bilhete, com motivo e saída; com --sobrescrever o arquivo chega igual"
hdiutil detach -quiet "$T/vol"

TRINTA=$((1024 * 1048576 * 30 / 100))
rm -f "$D"/*.bin "$D"/*.filehaul-parcial

echo "== Critério 10: kill -9 no emissor"
receber "$D"
filehaul enviar "$B" g1.bin --limite 100M >/dev/null 2>&1 &
p=$!
PIDS="$PIDS $p"
esperar_bytes "$D/g1.bin.filehaul-parcial" $TRINTA $p
nota "kill -9 com o parcial em $(tamanho "$D/g1.bin.filehaul-parcial") de 1073741824 bytes"
kill -9 $p
wait $p 2>/dev/null
filehaul enviar "$B" g1.bin --limite 100M >e10.out
r=$?
re=$(campo reaproveitados <e10.out)
nota "$(cat e10.out)"
[ $r -eq 0 ] && cmp -s g1.bin "$D/g1.bin" && [ "${re:-0}" -ge $((1024 * 1048576 / 4)) ]
veredito 10 $? "retomou com reaproveitados=$re (mínimo 268435456)"

echo "== Critério 11: kill -9 no receptor"
rm "$D/g1.bin"
filehaul enviar "$B" g1.bin --limite 100M >e11.out 2>e11.err &
p=$!
PIDS="$PIDS $p"
esperar_bytes "$D/g1.bin.filehaul-parcial" $TRINTA $p
kill -9 $RPID
wait $RPID 2>/dev/null
sleep 3
receber "$D"
wait $p
r=$?
nota "avisos do emissor: $(tr '\n' ' ' <e11.err)"
nota "$(cat e11.out)"
[ $r -eq 0 ] && cmp -s g1.bin "$D/g1.bin"
veredito 11 $? "receptor reiniciado depois de 3 s; o mesmo emissor reconectou e saiu com $r"

echo "== Critério 12: byte estragado no parcial"
rm "$D/g1.bin"
filehaul enviar "$B" g1.bin --limite 100M >/dev/null 2>&1 &
p=$!
PIDS="$PIDS $p"
esperar_bytes "$D/g1.bin.filehaul-parcial" $TRINTA $p
kill -9 $p
wait $p 2>/dev/null
sleep 1
original=$(dd if="$D/g1.bin.filehaul-parcial" bs=1 skip=1000 count=1 2>/dev/null | xxd -p)
printf '%02x' $((0x$original ^ 255)) | xxd -r -p | dd of="$D/g1.bin.filehaul-parcial" bs=1 seek=1000 conv=notrunc 2>/dev/null
! cmp -s -n 1001 g1.bin "$D/g1.bin.filehaul-parcial"
estragado=$?
filehaul enviar "$B" g1.bin >e12.out
r=$?
nota "$(cat e12.out)"
[ $estragado -eq 0 ] && [ $r -eq 0 ] && cmp -s g1.bin "$D/g1.bin" && [ "$(campo reaproveitados <e12.out)" -gt 0 ]
veredito 12 $? "byte 1000 invertido no parcial; o arquivo final chegou igual"

echo "== Critério 18: três arquivos, kill -9 no terceiro"
rm "$D/g1.bin"
arquivo a.bin 10
arquivo b.bin 10
arquivo c.bin 300
filehaul enviar "$B" a.bin b.bin c.bin --limite 100M >/dev/null 2>&1 &
p=$!
PIDS="$PIDS $p"
esperar_bytes "$D/c.bin.filehaul-parcial" $((100 * 1048576)) $p
kill -9 $p
wait $p 2>/dev/null
antes=$(stat -f '%i %Fm %N' "$D/a.bin" "$D/b.bin")
filehaul enviar "$B" a.bin b.bin c.bin >e18.out
r=$?
while read -r linha; do nota "$linha"; done <e18.out
depois=$(stat -f '%i %Fm %N' "$D/a.bin" "$D/b.bin")
nota "inode e data de a e b antes: $(echo "$antes" | tr '\n' ';')"
nota "depois: $(echo "$depois" | tr '\n' ';')"
[ $r -eq 0 ] && [ "$antes" = "$depois" ] && [ "$(grep -cE 'nome=[ab].bin .* enviados=0 ' e18.out)" -eq 2 ] &&
    cmp -s c.bin "$D/c.bin" && [ "$(grep 'nome=c.bin' e18.out | campo reaproveitados)" -gt 0 ]
veredito 18 $? "a e b conferidos sem regravar, c retomado e igual"

echo "== Critério 20: parcial maior que a origem, e origem vazia"
ok=0
for mib in 5 0; do
    n=c20_$mib.bin
    arquivo $n 50
    filehaul enviar "$B" $n --limite 40M >/dev/null 2>&1 &
    p=$!
    PIDS="$PIDS $p"
    esperar_bytes "$D/$n.filehaul-parcial" $((20 * 1048576)) $p
    kill -9 $p
    wait $p 2>/dev/null
    sleep 1
    sobra=$(tamanho "$D/$n.filehaul-parcial")
    arquivo $n $mib
    filehaul enviar "$B" $n >e20.out
    r=$?
    nota "parcial de $sobra bytes, origem de $(tamanho $n): saída $r, final de $(tamanho "$D/$n") bytes"
    { [ $r -eq 0 ] && [ "$sobra" -gt $((mib * 1048576)) ] && cmp -s $n "$D/$n"; } || ok=1
done
veredito 20 $ok "o arquivo final tem o tamanho e o conteúdo da origem"
parar
rm -f "$D"/*.bin g1.bin c.bin

cd "$PROJ" || exit 1
echo "== Critério 15: especificação e vetores"
cargo test --locked --test vetores >"$T/c15.log" 2>&1
r=$?
grep -E '^test ' "$T/c15.log" | limpo
nota "$(grep -m 1 'Versão 1' spec/filehaul-1.md)"
[ $r -eq 0 ] && grep -q '^Versão 1.0' spec/filehaul-1.md && grep -q 'cem_mil_entradas.*ok' "$T/c15.log"
veredito 15 $? "cargo test --locked --test vetores"

echo "== Critérios 19, 21 e 22: cargo test --locked --test retomada"
cargo test --locked --test retomada >"$T/retomada.log" 2>&1
r=$?
grep -E '^test |^running' "$T/retomada.log" | limpo
# criterio NÚMERO TESTE
criterio() {
    grep -q "^test $2 \.\.\. ok" "$T/retomada.log"
    veredito "$1" $(($? + r)) "teste $2"
}
criterio 19 queda_depois_do_nome_final_repete_sem_regravar
# Os cenários dos dois (releitura_demorada e cliente_calado_solta_a_sessao) rodam dentro do teste de prazo de 1 s.
criterio 21 com_prazo_de_1_segundo_o_sinal_de_vida_segura_a_conexao
criterio 22 com_prazo_de_1_segundo_o_sinal_de_vida_segura_a_conexao

echo "== Critérios 13 e 14: bench/comparar.py com o mesmo binário"
cmp -s "$T/inst/bin/filehaul" target/release/filehaul
mesmo=$?
python3 bench/comparar.py --saida "$T/comparacao.md" 2>&1 | limpo
[ -f "$T/comparacao.md" ] && sed -n '/^## Máquina/,/^## Método/p;/^## Arquivo inteiro/,/^## O que/p' "$T/comparacao.md" | limpo
# QA_SAIDA guarda o relatório da comparação.
[ -z "${QA_SAIDA:-}" ] || { mkdir -p "$QA_SAIDA" && cp "$T/comparacao.md" "$QA_SAIDA/"; }
for n in 13 14; do
    [ $mesmo -eq 0 ] && [ "$(grep -c "Critério $n.*\. Atingido" "$T/comparacao.md")" -eq $((n == 13 ? 2 : 1)) ]
    veredito $n $? "bench/comparar.py, binário idêntico ao instalado"
done

echo "== Fim"
echo "Critério 17 (CI): este script não confere. A prova está no GitHub Actions, citada em docs/validacao.md."
if [ -n "$FALHAS" ]; then
    echo "FALHARAM:$FALHAS"
    exit 1
fi
echo "Todos os critérios executados passaram."
