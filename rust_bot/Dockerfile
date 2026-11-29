# Multi-stage Dockerfile for Kazik Rust Bot (Hugging Face Spaces compatible, port 7860)
FROM rust:1.83-bookworm AS builder

RUN apt-get update && apt-get install -y --no-install-recommends \
    pkg-config \
    libssl-dev \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /src
COPY rust_bot/Cargo.toml rust_bot/Cargo.lock ./
COPY rust_bot/crates ./crates

# Build release binary for production
RUN cargo build --release --bin kazik-bot

FROM python:3.11-slim AS cards-prep
WORKDIR /prep
RUN python -m pip install --no-cache-dir pillow
COPY assets /prep/assets
COPY scripts/prepare_cards.py /prep/scripts/prepare_cards.py
RUN python -c "import base64, os; p='/prep/assets/rust_update_banner'; open(p+'.jpg','wb').write(base64.b64decode(open(p+'.b64').read())); os.remove(p+'.b64')" \
    && python /prep/scripts/prepare_cards.py

FROM debian:bookworm-slim AS runtime

RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates \
    libssl3 \
    fonts-dejavu-core \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --create-home --uid 1000 bot

WORKDIR /app

COPY --from=builder /src/target/release/kazik-bot /app/kazik-bot
COPY --from=cards-prep --chown=1000:1000 /prep/assets /app/assets
COPY --chown=1000:1000 v2/web /app/v2/web

RUN mkdir -p /app/data /app/logs && chown -R 1000:1000 /app

USER 1000
ENV PORT=7860 \
    WEB_SERVER_HOST=0.0.0.0 \
    ASSETS_ROOT=/app/assets \
    V2_WEB_DIR=/app/v2/web \
    RUST_LOG=info

EXPOSE 7860

CMD ["/app/kazik-bot"]
