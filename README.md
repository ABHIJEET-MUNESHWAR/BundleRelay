# BundleRelay

A **Jito-style MEV bundle relay** for Solana, written in production-grade async Rust.
BundleRelay accepts atomic, ordered **transaction bundles**, validates and simulates them,
then forwards the survivors to a downstream **block engine** ranked by tip — with a full
**resilience stack** (timeout → retry+backoff → circuit breaker → rate limiter) guarding the
forwarding boundary.

It is a sibling to **SolLander** (transaction landing) and **QuicForge** (QUIC latency lab)
and is built to the same workspace engineering guidelines. Where QuicForge *deliberately
omits* the circuit breaker and rate limiter (they would distort the latencies it measures),
BundleRelay **showcases them** — because protecting a downstream block engine from overload
and fast-failing when it is down is exactly the relay's job.

---

## Why this exists

On Solana, searchers submit **bundles** — atomic groups of transactions that must land
together, in order, or not at all — and attach a **tip** to win block space. A relay sits
between searchers and the block engine and must:

- **validate** bundles cheaply (size, count, tip floor) before doing expensive work,
- **simulate** them to estimate compute and reject failures early,
- **forward** accepted bundles to the block engine, **retrying** transient faults,
- **protect itself and the downstream**: rate-limit inbound load, and **trip a circuit
  breaker** when the block engine is unhealthy so it fails fast instead of piling on.

BundleRelay implements this pipeline behind a GraphQL API, with the network/validator pieces
swapped for deterministic **simulators** so the whole thing runs and tests end-to-end with no
external infrastructure.

---

## Architecture

Hexagonal / ports-and-adapters. Dependencies point inward; the domain core knows nothing
about GraphQL, HTTP, or any concrete adapter.

```
            ┌─────────────────────────────────────────────┐
            │              bundlerelay-node                │  composition root + CLI
            │   axum + async-graphql (HTTP/WS), telemetry  │  (serve / load)
            └───────────────┬───────────────┬─────────────┘
                            │               │
              ┌─────────────▼──────┐  ┌─────▼───────────────┐
              │  bundlerelay-api   │  │  bundlerelay-infra  │  adapters
              │  GraphQL schema    │  │  memory repo, bcast │  (simulators, store, bus)
              └─────────────┬──────┘  │  bus, simulators    │
                            │         └─────┬───────────────┘
                       ┌────▼───────────────▼────┐
                       │     bundlerelay-core     │  ports + RelayEngine (no I/O frameworks)
                       └────────────┬─────────────┘
                  ┌─────────────────▼───────────────────┐
        ┌─────────▼──────────┐              ┌────────────▼─────────┐
        │ bundlerelay-types  │              │ bundlerelay-resilience│
        │ domain model       │              │ timeout/retry/breaker │
        │ (no deps)          │              │ /rate-limit (no I/O)  │
        └────────────────────┘              └───────────────────────┘
```

| Crate | Responsibility | Depends on |
|---|---|---|
| `bundlerelay-types` | Domain model: `Bundle`, `RawTransaction`, `Lamports`, `Slot`, `BundleReceipt`, `BundleStatus`, `RejectReason`, `RelayStats`. Pure, no I/O. | — |
| `bundlerelay-resilience` | Reusable, framework-free `with_timeout`, `retry`/`RetryPolicy`, `CircuitBreaker`, `RateLimiter`, plus an injectable `Clock`. | `tokio`, `parking_lot` |
| `bundlerelay-core` | Ports (`BundleSimulator`, `BlockEngineClient`, `BundleRepository`, `EventSink`, `RelayEventStream`, `Clock`) + the `RelayEngine` pipeline and `RelayEvent`s. | `types`, `resilience` |
| `bundlerelay-infra` | Adapters: `MemoryBundleRepository`, `BroadcastEventSink`, `SystemClock`, and the `SimBundleSimulator` / `SimBlockEngine` (with `flaky`/`down` modes). | `types`, `core` |
| `bundlerelay-api` | `async-graphql` schema: queries, the `submitBundle` mutation, and the `bundleEvents` subscription. DTO anti-corruption layer. | `types`, `core` |
| `bundlerelay-node` | Composition root: wires adapters into the engine, serves axum (HTTP + WS), telemetry, and a CLI (`serve`, `load`). | all |

### The pipeline (`RelayEngine::submit`)

```
                       reject (state=rejected, with reason code)
                         ▲      ▲          ▲              ▲
   tip < floor ──────────┘      │          │              │
   rate limiter exhausted ──────┘          │              │
   circuit breaker OPEN ───────────────────┘              │
   simulation failed/timeout ─────────────────────────────┘
                                                           │
 Bundle ─► save Received ─► tip ✓ ─► rate ✓ ─► breaker ✓ ─► simulate ─► forward(retry+breaker) ─► Forwarded
              │                                                                                       │
              └──────────── publish RelayEvent on every transition (broadcast → subscription) ◄───────┘
```

Each stage publishes a `RelayEvent`; rejections are a **normal terminal outcome** (returned
as a receipt), not an error. `Err` from the engine is reserved for repository faults.

---

## Quick start

```bash
# Build everything
cargo build --release

# 1) Run a synthetic load through the full pipeline and print an acceptance report
./target/release/bundlerelay-node load --count 5000 --min-tip 0 --max-tip 4000

# 2) Serve the GraphQL API (HTTP + WebSocket subscriptions)
./target/release/bundlerelay-node serve --host 127.0.0.1 --port 8080
# open http://127.0.0.1:8080/graphql for the GraphiQL playground
```

Example `load` output (the rate limiter and tip floor are both visibly active):

```
BundleRelay load — submitting 5000 bundles (tip 0..=4000 lamports)

results:
  submitted : 5000
  forwarded :    200 ( 4.0%)
  rejected  :   4800 (96.0%)
      rate_limited               4302
      tip_too_low                498
  elapsed   :    8.9 ms
  throughput:   560000 bundles/s
```

---

## GraphQL API

The only non-GraphQL routes are operational probes (`/health/live`, `/health/ready`,
`/metrics`) — the correct use of REST.

### Submit a bundle

```graphql
mutation {
  submitBundle(input: {
    transactionsBase64: ["<base64 tx bytes>", "<base64 tx bytes>"]
    tipLamports: 50000
  }) {
    id
    state            # received | simulated | forwarded | landed | rejected
    rejectReason     # null unless rejected (e.g. "tip_too_low", "rate_limited")
    computeUnits
    targetSlot
  }
}
```

### Read models (CQRS read side)

```graphql
query {
  relayStats { received simulated forwarded landed rejected acceptanceRate }
  breakerState                      # closed | open | half_open
  topBundlesByTip(limit: 10) { id tipLamports state targetSlot }
  recentBundles(limit: 20) { id state rejectReason }
}
```

### Live events (subscription over WebSocket `/graphql/ws`)

```graphql
subscription {
  bundleEvents { kind bundleId tipLamports computeUnits slot rejectReason at }
}
```

A ready-to-import [Postman collection](postman/BundleRelay.postman_collection.json) covers
every operation.

---

## Resilience model

All of these live in `bundlerelay-resilience` (no I/O, fully unit-tested with a manual clock)
and are composed in `RelayEngine`:

| Concern | Mechanism | Where |
|---|---|---|
| **Timeout** | `with_timeout` wraps both simulate (`simulate_timeout`, 200 ms) and each forward attempt (`forward_timeout`, 500 ms). | every fallible boundary |
| **Retry + backoff** | forwarding retries up to `forward_attempts` with `forward_backoff` between tries; only retryable `PortError`s are retried. | forward path |
| **Circuit breaker** | `CircuitBreaker` (closed → open → half-open) trips after `failure_threshold` block-engine failures and fast-fails new bundles with `circuit_open` until a cooldown elapses. | block-engine boundary |
| **Rate limiter** | a token-bucket `RateLimiter` sheds inbound load beyond `rate_limit_capacity` / `rate_limit_per_sec`, rejecting with `rate_limited`. | inbound, before simulate |
| **DoS guard** | `limit_depth(12)` + `limit_complexity(256)` on the GraphQL schema. | API |
| **Graceful degradation** | every failure folds into a typed `RejectReason`; the relay never panics on a runtime path. | whole pipeline |

You can watch the breaker trip with the simulated `down` block engine — see the
`block_engine_down_rejects_as_unavailable_and_trips_breaker` test in `bundlerelay-core`.

---

## Observability

- **Structured `tracing`** (text or `--log-json` for shippers).
- **Prometheus** at `/metrics`: `bundlerelay_received_total`, `…_simulated_total`,
  `…_forwarded_total`, `…_rejected_total`, `bundlerelay_graphql_requests_total`.
- **Live subscription** for real-time inspection, plus an optional Prometheus stack:
  `docker compose --profile monitoring up`.

---

## CLI

```
bundlerelay-node serve [--host 127.0.0.1] [--port 8080]
bundlerelay-node load  [--count 1000] [--min-tip 0] [--max-tip 4000]
bundlerelay-node --log-json <serve|load>     # JSON logs
```

Configuration is via flags or env vars (`BUNDLERELAY_HOST`, `BUNDLERELAY_PORT`,
`BUNDLERELAY_LOG_JSON`, `RUST_LOG`) and an optional `.env` file.

---

## Development

```bash
cargo fmt --all
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace
cargo bench -p bundlerelay-node        # criterion: submit_single_bundle
```

- Pinned toolchain via [`rust-toolchain.toml`](rust-toolchain.toml) (1.89.0).
- `#![forbid(unsafe_code)]` in every crate.
- CI (`.github/workflows/ci.yml`): fmt + clippy (`-D warnings`) + test + `cargo audit`.

### Docker

```bash
docker build -t bundlerelay .
docker run --rm -p 8080:8080 bundlerelay                 # serve
docker run --rm bundlerelay load --count 5000            # one-shot load report
```

---

## Project status & limitations

See [`EVALUATION.md`](EVALUATION.md) for a candid, guideline-by-guideline self-assessment.
In short: the block engine and simulator are **deterministic in-process simulators** (so the
service runs and tests end-to-end without a validator); the `BundleSimulator` /
`BlockEngineClient` / `BundleRepository` ports are the documented seams where real Jito gRPC
clients and a partitioned SQL store drop in without touching the core.

## License

Apache-2.0 © Abhijeet Ashok Muneshwar
