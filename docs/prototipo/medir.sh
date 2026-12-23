#!/bin/bash
# Protótipo descartável: mede tcp+tls (1, 4 conexões), quic, scp e rsync em loopback.
# Uso: medir.sh PASTA_TEMPORARIA PASTA_DOS_BINARIOS   (portas 4210 e 4211)
# A pasta temporária tem de ser nova, criada com mktemp -d /private/tmp/filehaul-XXXXXX.
set -u
T=$1; B=$2; F=$T/origem.bin; S=$T/saida.bin
O="-i $T/id -o IdentitiesOnly=yes -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o BatchMode=yes -o LogLevel=ERROR"
[ -f $F ] || dd if=/dev/urandom of=$F bs=1m count=2048 2>/dev/null
[ -f $T/id ] || { ssh-keygen -q -t ed25519 -N '' -f $T/host; ssh-keygen -q -t ed25519 -N '' -f $T/id; cp $T/id.pub $T/authorized_keys; }
/usr/sbin/sshd -D -e -f /dev/null -p 4211 -o ListenAddress=127.0.0.1 -h $T/host \
  -o AuthorizedKeysFile=$T/authorized_keys -o UsePAM=no -o StrictModes=no -o PidFile=none \
  -o PasswordAuthentication=no -o KbdInteractiveAuthentication=no \
  -o "Subsystem=sftp /usr/libexec/sftp-server" 2>$T/sshd.log &
SSHD=$!; trap 'kill $SSHD 2>/dev/null' EXIT; sleep 1
ref=$(shasum -a 256 $F | cut -d' ' -f1)
confere() { [ "$(shasum -a 256 $S | cut -d' ' -f1)" = "$ref" ] && echo "  integridade ok" || echo "  INTEGRIDADE FALHOU"; rm -f $S $S.fp; }
medir() { local t0=$(python3 -c 'import time;print(time.time())'); "$@"; python3 -c "import time,sys;s=time.time()-$t0;print(f'{sys.argv[1]}: 2048 MiB em {s:.2f}s = {2048/s:.0f} MiB/s')" "$ROTULO"; }
for n in 1 4; do
  $B/tcp servidor 4210 $S $n & sleep 0.5
  SAIDA=$S $B/tcp cliente 4210 $F $n; wait %%; confere
done
$B/quic servidor 4210 $S & sleep 0.5
SAIDA=$S $B/quic cliente 4210 $F; wait %%; confere
ROTULO="scp" medir scp -q -P 4211 $O $F 127.0.0.1:$S; confere
ROTULO="rsync" medir rsync -e "ssh -p 4211 $O" $F 127.0.0.1:$S; confere
