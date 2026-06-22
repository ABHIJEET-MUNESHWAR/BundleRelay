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

[![CI](https://github.com/ABHIJEET-MUNESHWAR/BundleRelay/actions/workflows/ci.yml/badge.svg)](https://github.com/ABHIJEET-MUNESHWAR/BundleRelay/actions/workflows/ci.yml)
[![Rust](https://img.shields.io/badge/Rust-1.89-CE412B?logo=rust&logoColor=white)](https://www.rust-lang.org)
[![Edition](https://img.shields.io/badge/edition-2021-CE412B)](https://doc.rust-lang.org/edition-guide/)
[![License](https://img.shields.io/badge/license-Apache--2.0-blue)](Cargo.toml)

[![clippy](https://img.shields.io/badge/clippy-zero%20warnings-4B8BBE)](.github/workflows/ci.yml)
[![rustfmt](https://img.shields.io/badge/style-rustfmt-000000)](.github/workflows/ci.yml)
[![security audit](https://img.shields.io/badge/security-cargo--audit-success)](.github/workflows/ci.yml)
[![unsafe forbidden](https://img.shields.io/badge/unsafe-forbidden-success)](https://github.com/rust-secure-code/safety-dance)

[![Tokio](https://img.shields.io/badge/async-tokio-1A1A2E)](https://tokio.rs)
[![GraphQL](https://img.shields.io/badge/API-GraphQL-E10098?logo=graphql&logoColor=white)](https://async-graphql.github.io)
[![Docker](https://img.shields.io/badge/container-Docker-2496ED?logo=docker&logoColor=white)](Dockerfile)
[![PRs Welcome](https://img.shields.io/badge/PRs-welcome-brightgreen)](#)

[![Last commit](https://img.shields.io/github/last-commit/ABHIJEET-MUNESHWAR/BundleRelay)](https://github.com/ABHIJEET-MUNESHWAR/BundleRelay/commits)
[![Issues](https://img.shields.io/github/issues/ABHIJEET-MUNESHWAR/BundleRelay)](https://github.com/ABHIJEET-MUNESHWAR/BundleRelay/issues)
[![Stars](https://img.shields.io/github/stars/ABHIJEET-MUNESHWAR/BundleRelay?style=social)](https://github.com/ABHIJEET-MUNESHWAR/BundleRelay/stargazers)

---

## Table of Contents

- [Why this exists](#why-this-exists)
- [Architecture](#architecture)
  - [The pipeline (`RelayEngine::submit`)](#the-pipeline-relayenginesubmit)
  - [Component details](#component-details)
  - [Architecture flows](#architecture-flows)
- [Quick start](#quick-start)
- [GraphQL API](#graphql-api)
  - [Submit a bundle](#submit-a-bundle)
  - [Read models (CQRS read side)](#read-models-cqrs-read-side)
  - [Live events (subscription over WebSocket `/graphql/ws`)](#live-events-subscription-over-websocket-graphqlws)
- [Resilience model](#resilience-model)
- [Observability](#observability)
- [Profiling & flame graph](#profiling--flame-graph)
- [CLI](#cli)
- [Development](#development)
  - [Test results](#test-results)
  - [Docker](#docker)
- [Project status & limitations](#project-status--limitations)
- [License](#license)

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

### Component details

Every component maps to a box in the diagram. Dependencies point inward
(`node → api / infra / core → types`, with `resilience` a leaf utility); each crate carries
`#![forbid(unsafe_code)]`.

#### `bundlerelay-types` — domain model (zero I/O)

| Module | Key items | Responsibility |
|---|---|---|
| `ids.rs` | `BundleId`, `RawTransaction`, `Lamports`, `Slot` | Validated newtypes; `RawTransaction::new` and `Lamports::new` reject empty/oversized input. |
| `bundle.rs` | `Bundle`, `BundleReceipt`, `BundleStatus` | The atomic submit unit and its lifecycle receipt/state. |
| `stats.rs` | `RelayStats` | Counter snapshot: received, simulated, forwarded, landed, rejected, acceptance rate. |
| `error.rs` | `RejectReason` | The typed terminal-outcome reasons (`tip_too_low`, `rate_limited`, `circuit_open`, …). |

#### `bundlerelay-resilience` — framework-free guard toolbox (leaf)

| Module | Key items | Responsibility |
|---|---|---|
| `breaker.rs` | `CircuitBreaker` | **Headline.** closed → open → half-open; fast-fails when the block engine is unhealthy. |
| `rate_limit.rs` | `RateLimiter` | Token-bucket inbound back-pressure on a pluggable clock. |
| `retry.rs` | `retry`, `RetryPolicy` | Backoff retry of retryable forward faults. |
| `timeout.rs` | `with_timeout` | Deadline wrapper for simulate and each forward attempt. |
| `clock.rs` | `Clock`, `SystemClock` | Injectable time so every guard is testable with a manual clock. |

#### `bundlerelay-core` — ports + engine (inside the hexagon)

| Module | Key items | Responsibility |
|---|---|---|
| `ports.rs` | `BundleSimulator`, `BlockEngineClient`, `BundleRepository`, `EventSink`, `RelayEventStream`, `Clock` | The hexagonal ports the engine depends on. |
| `engine.rs` | `RelayEngine`, `RelayDeps`, `submit`, `forward_with_resilience`, `reject` | The **hot path**: validate → rate-limit → breaker → simulate → resilient forward → publish + save. |
| `config.rs` | `RelayConfig` | Tunables: tip floor, rate limit, timeouts, retry attempts/backoff, breaker thresholds. |
| `events.rs` | `RelayEvent` | The fan-out event emitted on every state transition. |
| `error.rs` | `PortError`, `CoreError` | Adapter-fault vs domain-outcome separation. |

#### `bundlerelay-infra` — adapters (outside the hexagon)

| Module | Key items | Responsibility |
|---|---|---|
| `repo.rs` | `MemoryBundleRepository` | In-memory `BundleRepository` read model (CQRS read side). |
| `events.rs` | `BroadcastEventSink` | `tokio::broadcast` bus implementing `EventSink` + the subscription stream. |
| `sim.rs` | `SimBundleSimulator`, `SimBlockEngine` | Deterministic simulators with `flaky` / `down` modes — the swapped-in network/validator. |
| `clock.rs` | `SystemClock` | Wall-clock adapter. |

#### `bundlerelay-api` — GraphQL surface

| Module | Key items | Responsibility |
|---|---|---|
| `schema.rs` | schema builder | Assembles the schema; applies `limit_depth(12)` + `limit_complexity(256)`. |
| `query.rs` | `QueryRoot` | `relayStats`, `breakerState`, `topBundlesByTip`, `recentBundles`. |
| `mutation.rs` | `MutationRoot` | `submitBundle` — the write path. |
| `subscription.rs` | `SubscriptionRoot` | `bundleEvents` over WebSocket. |
| `types.rs` | DTOs | Anti-corruption layer between domain types and the wire. |

#### `bundlerelay-node` — composition root (binary)

| Module | Key items | Responsibility |
|---|---|---|
| `main.rs` | CLI entry | `serve` / `load` via `clap`. |
| `config.rs` | node config | CLI/env → `RelayConfig`. |
| `startup.rs` | axum wiring | HTTP + WS routes, `/metrics`, graceful shutdown. |
| `telemetry.rs` | observability | `tracing` (text/JSON) + Prometheus recorder. |
| `load.rs` | `load` job | Drives synthetic bundles through the engine and prints the acceptance report. |

### Architecture flows

**1 · Submit flow** (write — `mutation submitBundle` / `load`)

```mermaid
flowchart TD
  B[Bundle in] --> SV[save Received]
  SV --> T{tip at or above floor}
  T -- no --> RJ[reject tip_too_low]
  T -- yes --> RL{rate limit ok}
  RL -- no --> RJ2[reject rate_limited]
  RL -- yes --> CB{breaker closed}
  CB -- open --> RJ3[reject circuit_open]
  CB -- closed --> SIM[simulate with timeout]
  SIM -- fail --> RJ4[reject sim_failed]
  SIM -- ok --> FW[forward: retry plus breaker plus timeout]
  FW -- fail --> RJ5[reject unavailable]
  FW -- ok --> FD[Forwarded]
  FD --> PUB[publish RelayEvent]
```

A bundle is persisted as `Received`, then runs the cheap tip-floor check, the **rate limiter**,
and the **circuit breaker** (each a terminal `reject` on failure). Survivors are simulated under
a timeout, then forwarded through `forward_with_resilience` (retry + backoff, breaker
book-keeping, per-attempt timeout). Every transition publishes a `RelayEvent`; a rejection is a
normal receipt, never an `Err`.

**2 · Resilient forward flow** — `forward_with_resilience` wraps each block-engine call in
`with_timeout`, retries retryable `PortError`s up to `forward_attempts` with `forward_backoff`,
and records success/failure into the `CircuitBreaker`; once the breaker is `open`, new bundles
fast-fail with `circuit_open` until the cooldown elapses.

**3 · Subscription / fan-out flow** — `bundleEvents` subscribes to the `BroadcastEventSink`;
every state transition is published to all WebSocket subscribers.

**4 · Read-model query flow** (CQRS read side) — `relayStats`, `breakerState`,
`topBundlesByTip`, and `recentBundles` read directly from `MemoryBundleRepository`.

**5 · `load` CLI flow** (offline) — generate synthetic bundles → `engine.submit` loop →
outcome tally → printed acceptance report (the throughput figures above). No network.

**6 · Bootstrap / serve flow** — `main` → `telemetry::init` → build `RelayEngine` + schema →
`startup` mounts HTTP + WS routes → serve until SIGINT/SIGTERM triggers graceful shutdown.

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

## Profiling & flame graph

The submit hot path is profiled in-process with the [`pprof`](https://github.com/tikv/pprof-rs)
sampling profiler wired into the criterion bench — **no `perf`, root, or kernel tuning required**
(it works inside WSL2/containers where `perf` usually does not). A `SIGPROF` timer samples the
call stack at 1 kHz and [`inferno`](https://github.com/jonhoo/inferno) renders the SVG.

[![BundleRelay submit flame graph](docs/flamegraph.svg)](docs/flamegraph.svg)

> The inline image is a snapshot — open [`docs/flamegraph.svg`](docs/flamegraph.svg) directly for
> the interactive, zoomable version.

Regenerate it any time:

```bash
cargo bench -p bundlerelay-node --bench relay_bench -- --profile-time 10 'submit_single_bundle'
cp target/criterion/submit_single_bundle/profile/flamegraph.svg docs/flamegraph.svg
```

**Reading the graph** (single bundle submit; width = share of on-CPU samples). The stack under
`RelayEngine::submit` traces the pipeline stages directly:

- **`Bundle::new` / `BundleId::generate`** — the per-iteration bundle construction (bench setup,
  not the engine).
- **`RateLimiter::try_acquire`** — the inbound rate-limit stage.
- **`with_timeout` → `forward_with_resilience`** — the timeout- and breaker-wrapped forward.
- **`BundleRepository::save` then `update`** — the two read-model writes (`Received` then
  `Forwarded`).
- **`EventSink::publish`** — the `tokio::broadcast` fan-out emitted on every transition.
- **`Clock::now`** — the rate-limiter and breaker timestamps.

Because the simulators are in-process and near-free, the visible cost is the **resilience
book-keeping plus the repo writes and broadcast** — an honest picture of where a relay spends
CPU once the (real-world) network forward is factored out.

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

### Test results

Latest `cargo test --workspace --all-features` run (Rust 1.89.0) — **47 passed, 0 failed, 0 ignored**:

| Suite | Tests | Result |
|---|---:|:--|
| `bundlerelay-infra` (unit) | 14 | ok |
| `bundlerelay-resilience` (unit) | 12 | ok |
| `bundlerelay-types` (unit) | 7 | ok |
| `bundlerelay-core` (unit) | 5 | ok |
| `bundlerelay-node` (unit) | 5 | ok |
| `bundlerelay-api` (unit) | 4 | ok |
| Doc-tests (6 crates) | 0 | ok |
| **Total** | **47** | **ok** |

<details>
<summary>Raw <code>cargo test</code> summary</summary>

```text
   Running unittests src/lib.rs (bundlerelay_infra)
test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
   Running unittests src/lib.rs (bundlerelay_resilience)
test result: ok. 12 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
   Running unittests src/lib.rs (bundlerelay_types)
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
   Running unittests src/lib.rs (bundlerelay_core)
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
   Running unittests src/lib.rs (bundlerelay_node)
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
   Running unittests src/lib.rs (bundlerelay_api)
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```
</details>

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
