# syntax=docker/dockerfile:1.7

FROM node:24-bookworm-slim AS web-builder
WORKDIR /src/web
COPY web/package.json web/package-lock.json ./
RUN npm ci --no-audit --no-fund
COPY web/ ./
RUN npm run build

FROM rust:1.101-bookworm AS rust-builder
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY apps/ apps/
COPY crates/ crates/
RUN cargo build --locked --release -p ai-crt

FROM debian:bookworm-slim AS runtime
RUN apt-get update \
    && apt-get install --yes --no-install-recommends ca-certificates curl \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 --home-dir /nonexistent --shell /usr/sbin/nologin ai-crt \
    && install -d -o 10001 -g 10001 /app/web /data
COPY --from=rust-builder /src/target/release/ai-crt /usr/local/bin/ai-crt
COPY --from=web-builder --chown=10001:10001 /src/web/dist/ /app/web/

ENV AI_CRT_WEB_ROOT=/app/web \
    AI_CRT_PROFILE_STORE=/data/profiles.json \
    AI_CRT_KNOWN_HOSTS=/data/known_hosts.json \
    RUST_LOG=ai_crt_server=info
USER 10001:10001
EXPOSE 8787
HEALTHCHECK --interval=20s --timeout=4s --start-period=10s --retries=3 \
    CMD curl --fail --silent http://127.0.0.1:8787/api/v1/health || exit 1

ENTRYPOINT ["/usr/local/bin/ai-crt"]
CMD ["serve", "--bind", "0.0.0.0:8787", "--web-root", "/app/web"]
