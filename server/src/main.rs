//! `xivsim-server [ADDR] [--trust-proxy] [--max-sessions N] [--max-peers N] [--create-per-min N] [--join-fail-per-min N] [--info-per-min N]`
//! (default 127.0.0.1:8787).
//! Behind a reverse proxy (TLS termination), pass `--trust-proxy` so the per-address limits use the client's address.

use std::net::SocketAddr;

#[tokio::main]
async fn main() {
    let mut addr = xivsim_server::DEFAULT_ADDR.to_string();
    let mut limits = xivsim_server::Limits::default();
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--trust-proxy" => limits.trust_proxy = true,
            "--max-sessions" => limits.max_sessions = args.next().and_then(|v| v.parse().ok()).unwrap_or(limits.max_sessions),
            "--max-peers" => limits.max_peers = args.next().and_then(|v| v.parse().ok()).unwrap_or(limits.max_peers),
            "--create-per-min" => limits.create_per_min = args.next().and_then(|v| v.parse().ok()).unwrap_or(limits.create_per_min),
            "--join-fail-per-min" => limits.join_fail_per_min = args.next().and_then(|v| v.parse().ok()).unwrap_or(limits.join_fail_per_min),
            "--info-per-min" => limits.info_per_min = args.next().and_then(|v| v.parse().ok()).unwrap_or(limits.info_per_min),
            _ => addr = a,
        }
    }
    let listener = match tokio::net::TcpListener::bind(&addr).await {
        Ok(l) => l,
        Err(e) => {
            eprintln!("cannot listen on {addr}: {e}");
            std::process::exit(1);
        }
    };
    println!("xivsim-server relay protocol {} listening on {addr}", xivsim_server::RELAY_PROTOCOL);
    let app = xivsim_server::app_with(limits).into_make_service_with_connect_info::<SocketAddr>();
    axum::serve(listener, app).await.unwrap();
}
