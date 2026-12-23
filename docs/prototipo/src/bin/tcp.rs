// tcp servidor <porta> <saida> <n> | tcp cliente <porta> <arquivo> <n> [pino_errado]
// Quadro: idx u64 | len u32 | blake3 32 | dados. len 0 encerra a conexão.
use proto::*;
use rustls::pki_types::ServerName;
use rustls::{ClientConnection, ServerConnection, StreamOwned};
use std::fs::File;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::FileExt;
use std::sync::Arc;
use std::time::Instant;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let n: usize = a[4].parse().unwrap();
    if a[1] == "servidor" {
        let (cfg, digital) = servidor();
        let cfg = Arc::new(cfg);
        std::fs::write(format!("{}.fp", a[3]), hex(&digital)).unwrap();
        let ouvinte = TcpListener::bind(("127.0.0.1", a[2].parse::<u16>().unwrap())).unwrap();
        let saida = Arc::new(File::create(&a[3]).unwrap());
        let fios: Vec<_> = (0..n)
            .map(|_| {
                let (tcp, _) = ouvinte.accept().unwrap();
                let (cfg, saida) = (cfg.clone(), saida.clone());
                std::thread::spawn(move || {
                    let mut tls = StreamOwned::new(ServerConnection::new(cfg).unwrap(), tcp);
                    let mut dados = vec![0u8; BLOCO];
                    let mut cab = [0u8; 44];
                    loop {
                        tls.read_exact(&mut cab).unwrap();
                        let idx = u64::from_be_bytes(cab[..8].try_into().unwrap());
                        let len = u32::from_be_bytes(cab[8..12].try_into().unwrap()) as usize;
                        if len == 0 {
                            break;
                        }
                        tls.read_exact(&mut dados[..len]).unwrap();
                        assert_eq!(blake3::hash(&dados[..len]).as_bytes(), &cab[12..44], "bloco {idx} corrompido");
                        saida.write_all_at(&dados[..len], idx * BLOCO as u64).unwrap();
                    }
                    tls.write_all(b"ok").unwrap();
                    tls.conn.send_close_notify();
                    tls.flush().unwrap();
                })
            })
            .collect();
        fios.into_iter().for_each(|f| f.join().unwrap());
        saida.sync_all().unwrap();
        return;
    }
    let mut digital = de_hex(&std::fs::read_to_string(format!("{}.fp", std::env::var("SAIDA").unwrap())).unwrap());
    if a.len() > 5 {
        digital[0] ^= 1;
    }
    let cfg = Arc::new(cliente(digital));
    let arquivo = Arc::new(File::open(&a[3]).unwrap());
    let tamanho = arquivo.metadata().unwrap().len();
    let blocos = tamanho.div_ceil(BLOCO as u64);
    let inicio = Instant::now();
    let fios: Vec<_> = (0..n as u64)
        .map(|fio| {
            let (cfg, arquivo) = (cfg.clone(), arquivo.clone());
            let porta: u16 = a[2].parse().unwrap();
            std::thread::spawn(move || {
                let tcp = TcpStream::connect(("127.0.0.1", porta)).unwrap();
                let nome = ServerName::try_from("filehaul").unwrap();
                let mut tls = StreamOwned::new(ClientConnection::new(cfg, nome).unwrap(), tcp);
                let mut dados = vec![0u8; BLOCO];
                for idx in (fio..blocos).step_by(n) {
                    let len = (tamanho - idx * BLOCO as u64).min(BLOCO as u64) as usize;
                    arquivo.read_exact_at(&mut dados[..len], idx * BLOCO as u64).unwrap();
                    tls.write_all(&idx.to_be_bytes()).unwrap();
                    tls.write_all(&(len as u32).to_be_bytes()).unwrap();
                    tls.write_all(blake3::hash(&dados[..len]).as_bytes()).unwrap();
                    tls.write_all(&dados[..len]).unwrap();
                }
                tls.write_all(&[0u8; 44]).unwrap();
                let mut ok = [0u8; 2];
                tls.read_exact(&mut ok).unwrap();
            })
        })
        .collect();
    fios.into_iter().for_each(|f| f.join().unwrap());
    let s = inicio.elapsed().as_secs_f64();
    println!("tcp+tls n={n}: {:.0} MiB em {s:.2}s = {:.0} MiB/s", tamanho as f64 / 1048576.0, tamanho as f64 / 1048576.0 / s);
}
