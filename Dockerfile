# syntax=docker/dockerfile:1

# ---- builder ----
FROM rust:1.89-slim-bookworm AS builder
WORKDIR /app

RUN apt-get update \
    && apt-get install -y --no-install-recommends pkg-config \
    && rm -rf /var/lib/apt/lists/*

COPY . .
RUN cargo build --release -p bundlerelay-node

# ---- runtime ----
FROM debian:bookworm-slim AS runtime
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && useradd -r -u 10001 bundlerelay

WORKDIR /app
COPY --from=builder /app/target/release/bundlerelay-node /usr/local/bin/bundlerelay-node

USER bundlerelay
ENV BUNDLERELAY_HOST=0.0.0.0 \
    BUNDLERELAY_PORT=8080 \
    BUNDLERELAY_LOG_JSON=true \
    RUST_LOG=info

EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/bundlerelay-node"]
# Default to the GraphQL server; override with e.g. `docker run … load --count 5000`.
CMD ["serve"]
