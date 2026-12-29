use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use tokio::net::TcpListener;
use tracing::{error, info};
use tracing_subscriber::EnvFilter;

use equinox_ai_gateway::config::GatewayConfig;
use equinox_ai_gateway::db::Database;
use equinox_ai_gateway::proxy::{build_router, AppState, IpRateLimiter};
use equinox_ai_gateway::router::{load_providers_from_file, spawn_health_poller};
use equinox_ai_gateway::settlement::{spawn_settlement_loop, ChainClient, JsonRpcChainClient};

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let cfg = match GatewayConfig::from_env() {
        Ok(c) => c,
        Err(err) => {
            error!(error = %err, "failed to load gateway configuration");
            std::process::exit(1);
        }
    };

    let db = match Database::open(&cfg.database_path) {
        Ok(d) => d,
        Err(err) => {
            error!(error = %err, path = %cfg.database_path, "failed to initialize SQLite database");
            std::process::exit(1);
        }
    };

    if let Err(err) = load_providers_from_file(&db, &cfg) {
        error!(error = %err, "failed to load AI providers");
        std::process::exit(1);
    }

    let http = match reqwest::Client::builder()
        .timeout(Duration::from_secs(cfg.upstream_timeout_secs))
        .build()
    {
        Ok(c) => c,
        Err(err) => {
            error!(error = %err, "failed to construct HTTP client");
            std::process::exit(1);
        }
    };

    let chain: Arc<dyn ChainClient> = match JsonRpcChainClient::new(
        &cfg.equinox_rpc_url,
        cfg.equinox_rpc_bearer_token.clone(),
        Duration::from_secs(10),
    ) {
        Ok(c) => Arc::new(c),
        Err(err) => {
            error!(error = %err, "failed to initialize Equinox JSON-RPC client");
            std::process::exit(1);
        }
    };

    let _health_handle = spawn_health_poller(db.clone(), http.clone(), cfg.clone());
    let _settlement_handle = spawn_settlement_loop(db.clone(), cfg.clone(), chain.clone());

    let rate_limiter = Arc::new(IpRateLimiter::new(cfg.rate_limit_rpm));
    let state = AppState {
        config: cfg.clone(),
        db,
        chain,
        http,
        rate_limiter,
    };

    let app = build_router(state);
    let listener = match TcpListener::bind(&cfg.bind_addr).await {
        Ok(l) => l,
        Err(err) => {
            error!(bind = %cfg.bind_addr, error = %err, "failed to bind gateway listener");
            std::process::exit(1);
        }
    };

    info!(
        bind = %cfg.bind_addr,
        chain_id = cfg.equinox_chain_id,
        protocol_fee_bps = cfg.protocol_fee_bps,
        settlement_dry_run = cfg.settlement_dry_run,
        "equinox-ai-gateway listening"
    );

    if let Err(err) = axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await
    {
        error!(error = %err, "gateway server exited with error");
        std::process::exit(1);
    }
}
