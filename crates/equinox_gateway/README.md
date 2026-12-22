# `equinox_gateway` — Enterprise Master Bridge & Real-Time Gateway

`crates/equinox_gateway` is a zero-`unsafe` (`#![forbid(unsafe_code)]`) Rust master bridge, multi-node Quorum RPC router with Anti-Fork Shield, and 1-second WebSocket push engine for **Equinox (EQX)**, **Bitcoin**, **Ethereum**, **Solana**, and **Arbitrum**. Built with `axum`, `tokio`, `reqwest` (pure-Rust `rustls-tls`, zero OpenSSL), `tower`, and `ed25519-dalek`.

## Environment Configuration

- `PORT` (default `8080`)
- `UPSTREAM_NODES` (comma-separated upstream URLs)
- `PRIMARY_SEALER_URL` (primary sealer/writer node for write RPCs)
- `GATEWAY_API_KEYS` (comma-separated API keys checked in constant time)
- `MAX_BODY_BYTES` (default `2097152` = 2 MB)
- `RATE_LIMIT_PER_MIN` (default `600`)
- `GATEWAY_PROBE_INTERVAL_MS` (default `3000` ms = 3s Quorum & Anti-Fork Shield)
- `GATEWAY_WS_INTERVAL_MS` (default `1000` ms = 1s WebSocket delta & push loop)
- `GATEWAY_BRIDGE_VALIDATOR_PUBKEYS` (comma-separated Ed25519 verifying pubkey hex strings)
- `GATEWAY_BRIDGE_HOURLY_OUTFLOW_LIMIT` (hourly outflow cap in atomic units)

## Endpoints

- `POST /rpc` & `POST /rpc/{chain}` — Quorum Read RPC (with 1s balance TTL & long block/TX TTL cache), JSON-RPC Batching, Primary + Async Fan-Out Write RPC
- `POST /bridge/quote` — Native fee, gas abstraction fee & ETA quote
- `POST /bridge/intent` — Register user-signed cross-chain intent
- `POST /bridge/attest` — m-of-n Ed25519 Quorum verification, replay guard, hourly outflow cap & accounting invariant circuit breaker
- `GET /bridge/status/{intent_id}` — Intent status & bridge circuit breaker state
- `GET /ws` — Live 1s WebSocket push (`subscribe_address`, `unsubscribe_address`, `subscribe_blocks`, `ping`)
- `GET /health` — Quorum status, quarantined/circuit-broken nodes, bridge PAUSE status, active WS clients
- `GET /api/v1/labels` (optional `?network=testnet|mainnet`) — Strictly Read-Only GitOps public address labels from `config/labels.json` with `Cache-Control` & `ETag` (updated solely via GitHub Pull Request to `config/labels.json`)
- `GET /metrics` — Prometheus exposition format

## Deploy

```bash
# Native binary
cargo run --release --manifest-path crates/equinox_gateway/Cargo.toml -- --demo-mode

# Docker Compose (from repository root)
docker compose -f docker-compose.gateway.yml up -d --build
```
