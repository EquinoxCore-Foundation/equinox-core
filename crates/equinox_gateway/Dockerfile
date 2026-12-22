# Lightweight Multi-Stage Linux Image for Equinox Master Bridge & Gateway (Pure-Rust rustls, Zero OpenSSL)
# Build from repository root:
#   docker build -f crates/equinox_gateway/Dockerfile -t equinox-gateway:latest .

FROM rust:1.84-bookworm AS builder

WORKDIR /build

# Copy path dependency + gateway crate
COPY config ./config
COPY crates/equinox_consensus ./crates/equinox_consensus
COPY crates/equinox_gateway ./crates/equinox_gateway

WORKDIR /build/crates/equinox_gateway
RUN cargo build --release --locked 2>/dev/null || cargo build --release

FROM debian:bookworm-slim

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --create-home --shell /bin/sh equinox \
    && mkdir -p /app \
    && chown -R equinox:equinox /app

COPY --from=builder /build/crates/equinox_gateway/target/release/equinox_gateway /usr/local/bin/equinox_gateway
COPY --from=builder /build/config /app/config

WORKDIR /app
USER equinox

ENV PORT=8080
ENV GATEWAY_HOST=0.0.0.0
ENV MAX_BODY_BYTES=2097152
ENV RATE_LIMIT_PER_MIN=600
ENV RUST_LOG=info

EXPOSE 8080

HEALTHCHECK --interval=15s --timeout=5s --start-period=5s --retries=3 \
    CMD curl -fsS "http://127.0.0.1:${PORT:-8080}/health" || exit 1

CMD ["sh", "-c", "exec equinox_gateway --host ${GATEWAY_HOST:-0.0.0.0} --port ${PORT:-8080}"]
