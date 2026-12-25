# filehaul

Sends a large file from one machine to another from the terminal, over TLS 1.3, with no SSH account on the destination and no third-party service. Integrity is checked per block and for the whole file, and an interrupted transfer resumes when you run the same command again.

![Waybill of a 1 GiB file: the first trip stopped at 520 MiB and the second one carried the remaining 504 MiB](docs/evidencias/design/fold-light-1440.jpg)

Program messages and the full documentation are in Portuguese: see [README.md](README.md).

## Install

Requires Rust 1.91+ and a C compiler. From the project folder, on both machines:

```sh
cargo install --path . --locked
```

## Use

```sh
# destination: prints a ticket (filehaul1://...) and keeps running until Ctrl-C
filehaul receber ~/Downloads

# source
filehaul enviar 'filehaul1://...' video.mkv
```

The ticket is a secret: anyone holding it can write new files into the destination folder. Use `filehaul enviar - video.mkv` to read it from standard input, and `filehaul receber DIR --novo-bilhete` to replace it.

On volumes without hard links (exFAT, FAT) the receiver needs `--sobrescrever`, which replaces an existing file with the same name.

Used and measured on macOS ARM64 over loopback; on Linux only the test suite runs, in CI. Real networks and Windows are not covered. The protocol is specified in [spec/filehaul-1.md](spec/filehaul-1.md) (Portuguese).
