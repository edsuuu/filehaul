# Protótipo descartado

Não é código do produto. Serviu para escolher o transporte; os números estão em `docs/arquitetura.md`.

- `src/lib.rs`: TLS 1.3 com pino de certificado (o verificador é o trecho que vale reler).
- `src/bin/tcp.rs`: N conexões TCP + TLS, bloco de 4 MiB com hash BLAKE3.
- `src/bin/quic.rs`: o mesmo quadro sobre um fluxo QUIC.
- `medir.sh`: roda os dois contra `scp` e `rsync`, com `sshd` sem privilégio em `127.0.0.1:4211`.

Para repetir, na raiz do projeto, compile numa pasta temporária:

```
T=$(mktemp -d /private/tmp/filehaul-XXXXXX)
CARGO_BUILD_JOBS=2 CARGO_TARGET_DIR=$T/target python3 ../programa/bin/vez pesado 3 \
  cargo build --release --manifest-path docs/prototipo/Cargo.toml
python3 ../programa/bin/vez pesado 3 docs/prototipo/medir.sh $T $T/target/release
rm -rf $T
```

Sem `Cargo.lock`: as versões estão fixadas com `=` no `Cargo.toml`, as transitivas não.
