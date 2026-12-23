// quic servidor <porta> <saida> | quic cliente <porta> <arquivo>. Um fluxo, mesmo quadro do tcp.rs.
use proto::*;
use quinn::crypto::rustls::{QuicClientConfig, QuicServerConfig};
use quinn::{Endpoint, TransportConfig, VarInt};
use std::os::unix::fs::FileExt;
use std::sync::Arc;
use std::time::Instant;

fn transporte() -> Arc<TransportConfig> {
    let mut t = TransportConfig::default();
    t.stream_receive_window(VarInt::from_u32(64 << 20));
    t.receive_window(VarInt::from_u32(256 << 20));
    t.send_window(256 << 20);
    Arc::new(t)
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().collect();
    let porta: u16 = a[2].parse().unwrap();
    if a[1] == "servidor" {
        let (cfg, digital) = servidor();
        std::fs::write(format!("{}.fp", a[3]), hex(&digital)).unwrap();
        let mut sc = quinn::ServerConfig::with_crypto(Arc::new(QuicServerConfig::try_from(cfg).unwrap()));
        sc.transport_config(transporte());
        let ep = Endpoint::server(sc, ([127, 0, 0, 1], porta).into()).unwrap();
        let con = ep.accept().await.unwrap().await.unwrap();
        let mut rx = con.accept_uni().await.unwrap();
        let saida = std::fs::File::create(&a[3]).unwrap();
        let mut dados = vec![0u8; BLOCO];
        let mut cab = [0u8; 44];
        loop {
            rx.read_exact(&mut cab).await.unwrap();
            let idx = u64::from_be_bytes(cab[..8].try_into().unwrap());
            let len = u32::from_be_bytes(cab[8..12].try_into().unwrap()) as usize;
            if len == 0 {
                break;
            }
            rx.read_exact(&mut dados[..len]).await.unwrap();
            assert_eq!(blake3::hash(&dados[..len]).as_bytes(), &cab[12..44]);
            saida.write_all_at(&dados[..len], idx * BLOCO as u64).unwrap();
        }
        saida.sync_all().unwrap();
        let mut tx = con.open_uni().await.unwrap();
        tx.write_all(b"ok").await.unwrap();
        tx.finish().unwrap();
        con.closed().await;
        return;
    }
    let digital = de_hex(&std::fs::read_to_string(format!("{}.fp", std::env::var("SAIDA").unwrap())).unwrap());
    let mut cc = quinn::ClientConfig::new(Arc::new(QuicClientConfig::try_from(cliente(digital)).unwrap()));
    cc.transport_config(transporte());
    let mut ep = Endpoint::client(([127, 0, 0, 1], 0).into()).unwrap();
    ep.set_default_client_config(cc);
    let arquivo = std::fs::File::open(&a[3]).unwrap();
    let tamanho = arquivo.metadata().unwrap().len();
    let inicio = Instant::now();
    let con = ep.connect(([127, 0, 0, 1], porta).into(), "filehaul").unwrap().await.unwrap();
    let mut tx = con.open_uni().await.unwrap();
    let mut dados = vec![0u8; BLOCO];
    for idx in 0..tamanho.div_ceil(BLOCO as u64) {
        let len = (tamanho - idx * BLOCO as u64).min(BLOCO as u64) as usize;
        arquivo.read_exact_at(&mut dados[..len], idx * BLOCO as u64).unwrap();
        tx.write_all(&idx.to_be_bytes()).await.unwrap();
        tx.write_all(&(len as u32).to_be_bytes()).await.unwrap();
        tx.write_all(blake3::hash(&dados[..len]).as_bytes()).await.unwrap();
        tx.write_all(&dados[..len]).await.unwrap();
    }
    tx.write_all(&[0u8; 44]).await.unwrap();
    tx.finish().unwrap();
    let mut rx = con.accept_uni().await.unwrap();
    let mut ok = [0u8; 2];
    rx.read_exact(&mut ok).await.unwrap();
    let s = inicio.elapsed().as_secs_f64();
    println!("quic n=1: {:.0} MiB em {s:.2}s = {:.0} MiB/s", tamanho as f64 / 1048576.0, tamanho as f64 / 1048576.0 / s);
    con.close(0u32.into(), b"fim");
    ep.wait_idle().await;
}
