# Build the Rust API as a small, non-root container image.
FROM rust:1-slim-bookworm AS builder
WORKDIR /app

COPY backend/Cargo.toml backend/Cargo.lock ./
COPY backend/src ./src
RUN cargo build --release

FROM debian:bookworm-slim AS runtime
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd --system --gid 10001 app \
    && useradd --system --uid 10001 --gid app --home-dir /nonexistent --shell /usr/sbin/nologin app

COPY --from=builder /app/target/release/anime-vinyl-api /usr/local/bin/anime-vinyl-api

ENV PORT=8080
ENV RUST_LOG=info
EXPOSE 8080
USER 10001:10001
ENTRYPOINT ["/usr/local/bin/anime-vinyl-api"]
