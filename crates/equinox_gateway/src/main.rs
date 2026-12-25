#![forbid(unsafe_code)]

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use tokio::net::TcpListener;
use tracing::{info, warn};
use tracing_subscriber::EnvFilter;

use equinox_gateway::config::GatewayConfig;
use equinox_gateway::server::{build_router, spawn_background_engines, GatewayState};

fn print_help() {
    println!(
        "Equinox Master Bridge & Real-Time Gateway v{}\n\
         Usage: equinox_gateway [OPTIONS]\n\n\
         Options:\n\
           --config <PATH>           Load JSON configuration file\n\
           --host <IP>               Bind address (default: 0.0.0.0)\n\
           --port <PORT>             Listen port (default: $PORT or 8080)\n\
           --quorum <N>              Override multi-node quorum threshold\n\
           --probe-interval-ms <MS>  Upstream Quorum/Anti-Fork probe interval (default: 3000)\n\
           --ws-interval-ms <MS>     WebSocket push interval in ms (default: 1000)\n\
           --demo-mode               Enable deterministic simulated multi-chain nodes\n\
           -h, --help                Show this help message",
        env!("CARGO_PKG_VERSION")
    );
}

#[tokio::main]
async fn main() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt().with_env_filter(filter).init();

    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut config_path: Option<PathBuf> = None;
    let mut host_override: Option<String> = None;
    let mut port_override: Option<u16> = None;
    let mut quorum_override: Option<usize> = None;
    let mut probe_interval_override: Option<u64> = None;
    let mut ws_interval_override: Option<u64> = None;
    let mut demo_override: Option<bool> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => {
                print_help();
                return;
            }
            "--config" => {
                i += 1;
                config_path = args.get(i).map(PathBuf::from);
            }
            "--host" => {
                i += 1;
                host_override = args.get(i).cloned();
            }
            "--port" => {
                i += 1;
                port_override = args.get(i).and_then(|s| s.parse::<u16>().ok());
            }
            "--quorum" => {
                i += 1;
                quorum_override = args.get(i).and_then(|s| s.parse::<usize>().ok());
            }
            "--probe-interval-ms" => {
                i += 1;
                probe_interval_override = args.get(i).and_then(|s| s.parse::<u64>().ok());
            }
            "--ws-interval-ms" => {
                i += 1;
                ws_interval_override = args.get(i).and_then(|s| s.parse::<u64>().ok());
            }
            "--demo-mode" => {
                demo_override = Some(true);
            }
            other => {
                warn!("Ignoring unrecognized CLI flag: {other}");
            }
        }
        i += 1;
    }

    let mut config = if let Some(path) = config_path {
        match GatewayConfig::from_json_file(&path) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("Configuration error: {e}");
                std::process::exit(1);
            }
        }
    } else {
        GatewayConfig::default()
    };

    config.apply_env_overrides();

    if let Some(h) = host_override {
        config.host = h;
    }
    if let Some(p) = port_override {
        config.port = p;
    }
    if let Some(q) = quorum_override {
        let q = q.max(1);
        for pool in config.chains.values_mut() {
            pool.quorum_threshold = q;
        }
    }
    if let Some(ms) = probe_interval_override {
        config.probe_interval_ms = ms.max(500);
    }
    if let Some(ms) = ws_interval_override {
        config.ws_push_interval_ms = ms.max(100);
    }
    if let Some(demo) = demo_override {
        config.demo_mode = demo;
    }

    if let Err(e) = config.validate_bind_policy() {
        eprintln!("Security bind policy error: {e}");
        std::process::exit(1);
    }

    let bind_addr: SocketAddr = format!("{}:{}", config.host, config.port)
        .parse()
        .unwrap_or_else(|e| {
            eprintln!("Invalid bind address '{}:{}': {e}", config.host, config.port);
            std::process::exit(1);
        });

    let state = GatewayState::build(config).unwrap_or_else(|e| {
        eprintln!("Failed to initialize gateway state: {e}");
        std::process::exit(1);
    });

    let init_state = Arc::clone(&state);
    tokio::spawn(async move {
        let _ = init_state.quorum.probe_all_chains().await;
    });

    spawn_background_engines(Arc::clone(&state)).await;

    let app = build_router(Arc::clone(&state));
    let listener = TcpListener::bind(bind_addr).await.unwrap_or_else(|e| {
        eprintln!("Failed to bind {bind_addr}: {e}");
        std::process::exit(1);
    });

    info!(
        "Equinox Gateway listening on http://{} (ws://{}/ws, probe={}ms, ws_push={}ms, demo_mode={})",
        bind_addr,
        bind_addr,
        state.config.probe_interval_ms,
        state.config.ws_push_interval_ms,
        state.config.demo_mode
    );

    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await
    .unwrap_or_else(|e| {
        eprintln!("Server exited with error: {e}");
        std::process::exit(1);
    });
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sig) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sig.recv().await;
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
    info!("Shutdown signal received, draining Equinox Gateway...");
}
