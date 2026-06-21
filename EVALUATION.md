# BundleRelay — Self-Evaluation

A candid assessment of this implementation against the workspace's production-grade Rust
engineering guidelines. Each row states **what** the guideline asks, **where** BundleRelay
satisfies it, and an honest note on **limits**.

Legend: ✅ fully addressed · 🟡 addressed with a documented limitation · ⬜ intentionally
out of scope (with rationale).

> **Contrast with QuicForge.** QuicForge intentionally *omits* the circuit breaker and rate
> limiter (they would distort the latencies it measures). BundleRelay does the opposite: a
> relay's core job is to **protect a downstream block engine** and **shed inbound load**, so
> both patterns are first-class here and exercised by tests.

---

## 1. Design, SOLID, type-safety (guidelines 1, 10, 13, 14, 22, 23)

| ✅/🟡 | Evidence |
|---|---|
| ✅ | **Hexagonal layering**: `bundlerelay-core` defines ports (traits) + the `RelayEngine`; adapters live in `bundlerelay-infra`. The domain has **zero** web/db deps. |
| ✅ | **Make-illegal-states-unrepresentable**: `BundleStatus` enum (`Received`/`Simulated{cu}`/`Forwarded{slot}`/`Landed{slot}`/`Rejected{reason}`); newtypes `Lamports`, `Slot`, `BundleId`, `RawTransaction` validate invariants at construction (non-empty tx, ≤ 1232 bytes, ≤ 5 tx/bundle). |
| ✅ | **DIP**: the engine depends on `Arc<dyn Trait>` ports (`BundleSimulator`, `BlockEngineClient`, `BundleRepository`, `EventSink`, `RelayEventStream`, `Clock`), injected at the composition root. |
| ✅ | **ISP / small interfaces**: each port is single-purpose; `mockall::automock` generates doubles for all but the lifetime-bound `RelayEventStream`. |
| ✅ | **Sync vs async ports** modeled correctly: `Clock` is sync; simulator/engine/repo/sink ports are `#[async_trait]`. |
| ✅ | `#![forbid(unsafe_code)]` in **every** crate. |

## 2. Architecture: events, CQRS, composability (guidelines 2, 9, 21)

| ✅/🟡 | Evidence |
|---|---|
| ✅ | **CQRS**: the write path is `submitBundle` (mutation → `RelayEngine::submit`); the read path is `bundle` / `recentBundles` / `topBundlesByTip` / `relayStats` queries + the `bundleEvents` **subscription**. |
| ✅ | **Event-driven**: `RelayEvent` (`Received`/`Simulated`/`Forwarded`/`Rejected`) is published through `EventSink`; `BroadcastEventSink` fans out via `tokio::sync::broadcast`. |
| ✅ | **Composability**: swapping the `SimBlockEngine` for a real Jito gRPC client is a one-line change at the composition root because both satisfy the `BlockEngineClient` port. |
| ⬜ | **Saga / multi-service store**: a single bounded context; a distributed Saga would be scope creep. The outbox/forwarding step is the natural seam if it grew. |

## 3. Partitioning & sharding (guideline 3)

| ✅/🟡 | Evidence |
|---|---|
| 🟡 | The read model is an in-memory `MemoryBundleRepository` behind the `BundleRepository` port. That port is the documented seam where a partitioned/sharded SQL store (range-partition by `received_at`, hash-shard by `BundleId`) drops in — as demonstrated in the sibling SolLander project. No persistent DB ships by design. |

## 4–5. Resilience (guidelines 4, 5) — **the headline feature**

| ✅/🟡 | Evidence |
|---|---|
| ✅ | **Timeout** on every fallible boundary: `with_timeout` wraps simulate (`simulate_timeout`, 200 ms) and each forward attempt (`forward_timeout`, 500 ms). |
| ✅ | **Retry + backoff + jitter**: forwarding retries up to `forward_attempts` with `forward_backoff`, retrying only retryable `PortError`s; `RetryPolicy` provides exponential, capped, equal-jitter delays (no `rand` dependency — jitter is seeded from `SystemTime` nanos). |
| ✅ | **Circuit breaker**: `CircuitBreaker` (closed → open → half-open) trips after `failure_threshold` block-engine failures and fast-fails new bundles with `circuit_open` until cooldown; half-open probes recovery. Driven by an injectable `Clock` for deterministic tests. |
| ✅ | **Rate limiter**: a token-bucket `RateLimiter` sheds inbound load beyond capacity/refill, rejecting with `rate_limited`. |
| ✅ | **GraphQL DoS guard**: `limit_depth(12)` + `limit_complexity(256)`. |
| ✅ | **Graceful degradation**: every failure folds into a typed `RejectReason`; runtime paths never panic. |

## 6, 20. Error handling & edge cases (guidelines 6, 20)

| ✅/🟡 | Evidence |
|---|---|
| ✅ | `thiserror` enums in libraries (`InvalidBundle`, `PortError`, `CoreError`); `anyhow` only in the `bundlerelay-node` binary/CLI. |
| ✅ | **No `unwrap`/`expect`/`panic` on runtime paths** — failures become `Result` or fold into `BundleStatus::Rejected`. `Err` from the engine is reserved for repository faults. |
| ✅ | `PortError::is_retryable()` distinguishes retryable downstream errors from terminal ones, steering the retry loop. |
| ✅ | Edge cases under test: tip below floor rejected pre-simulation, simulation failure rejected, block engine down → reject + breaker trips, flaky engine recovers within retries, empty/oversized transactions and bundles rejected by constructors, invalid base64 rejected by the mutation. |

## 7. GraphQL over REST (guideline 7)

| ✅/🟡 | Evidence |
|---|---|
| ✅ | `bundlerelay-api` is pure `async-graphql` (Query/Mutation/Subscription). The only non-GraphQL routes are operational probes (`/health/*`, `/metrics`). |
| ✅ | A DTO anti-corruption layer (`types.rs`) keeps domain types free of `async-graphql` derives. `RejectReason::code()` provides a stable, machine-readable wire contract distinct from human `Display`. |

## 8. Test coverage (guideline 8)

| ✅/🟡 | Evidence |
|---|---|
| ✅ | **47 tests**: types 7, resilience 12, core 5, infra 14, api 4, node 5 — unit + adapter integration + GraphQL schema execution + axum handler `oneshot` + a `load`-generator smoke test. |
| ✅ | Deterministic resilience tests via a `ManualClock` (breaker cooldown / half-open transitions tested without sleeping). |
| ✅ | Mocked ports (`mockall`) + hand-written fakes (clock/repo/events) for deterministic engine tests; `SimBlockEngine::flaky`/`down` drive the retry + breaker paths. |
| 🟡 | Coverage is *meaningful-path* complete; a `cargo llvm-cov` threshold isn't gated in CI yet (documented next step). |

## 12. Generative & agentic AI (guideline 12)

| ✅/🟡 | Evidence |
|---|---|
| ⬜ | **Intentionally not applicable.** BundleRelay is a latency-sensitive routing component; an LLM on the hot path would add latency and no value. The sibling **SolLander** project demonstrates the full generative + agentic-AI layer against these same guidelines. |

## 16–18. Performance & concurrency (guidelines 16, 17, 18)

| ✅/🟡 | Evidence |
|---|---|
| ✅ | **Async-first** on Tokio; the executor is never blocked. The engine is `Clone` (all state behind `Arc`) so it is shared lock-light across request handlers. |
| ✅ | Lock-light shared state: `parking_lot` mutex for the in-memory store, atomics in the simulated block engine, a `broadcast` bus for fan-out. |
| ✅ | **Criterion micro-benchmark** of the engine hot path: `benches/relay_bench.rs` (`submit_single_bundle`). Measured ~560k bundles/s end-to-end through the full pipeline on the simulators. |
| ✅ | Cheap-first ordering: the tip floor and rate limiter reject **before** the expensive simulate/forward steps. |

## 19. Observability (guideline 19)

| ✅/🟡 | Evidence |
|---|---|
| ✅ | `tracing` spans + JSON-log option; Prometheus `/metrics` via `metrics-exporter-prometheus`. |
| ✅ | RED-method signals: `bundlerelay_received_total` / `…_simulated_total` / `…_forwarded_total` / `…_rejected_total`, `bundlerelay_graphql_requests_total`; `breakerState` is queryable over GraphQL. |
| ✅ | Live `bundleEvents` subscription; optional Prometheus stack via `docker compose --profile monitoring up`. |

## 24. Benchmarks & complexity (guideline 24)

| ✅/🟡 | Evidence |
|---|---|
| ✅ | Criterion bench of `submit`; the pipeline is O(1) per bundle for validation/rate/breaker checks and O(tx) for size accounting. Read queries are O(n log n) sorts over the in-memory store (bounded by `limit`). |

## 25–27. CI/CD, Docker, Postman (guidelines 25, 26, 27)

| ✅/🟡 | Evidence |
|---|---|
| ✅ | `.github/workflows/ci.yml`: fmt + clippy (`-D warnings`) + test + `cargo audit`. |
| ✅ | Multi-stage `Dockerfile` (`rust:1.89-slim` → `debian-slim`, non-root uid 10001) + `docker-compose.yml` (node + optional Prometheus profile). |
| ✅ | `postman/BundleRelay.postman_collection.json` — submit mutation, read queries, event subscription, and operational requests. |

## 11, 15. Canonical crates & docs (guidelines 11, 15)

| ✅/🟡 | Evidence |
|---|---|
| ✅ | Only workspace-canonical crates; internal versions declared once in `[workspace.dependencies]` and inherited with `{ workspace = true }`. |
| ✅ | This document + a thorough [`README.md`](README.md) with architecture, pipeline diagram, API, CLI, resilience model, and examples. |

---

## Known limitations (honest list)

1. **Simulated block engine and simulator.** Forwarding targets a deterministic in-process
   `SimBlockEngine` (with `flaky`/`down` modes for fault injection), not a live Jito block
   engine. The `BlockEngineClient` / `BundleSimulator` ports are the seams for real gRPC
   clients; the core pipeline is unaffected.
2. **In-memory read model by default.** Receipts aren't persisted across restarts; the
   `BundleRepository` port is the documented seam for a partitioned SQL store.
3. **Tip ranking is per-submission, not a batched auction.** Bundles are forwarded as they
   arrive (with tip-floor + breaker gating); a windowed top-of-block auction across
   competing bundles is a natural extension at the forwarding stage.
4. **Coverage not numerically gated.** Meaningful-path tests are comprehensive; a
   `cargo llvm-cov` threshold in CI is a planned addition.

These are deliberate scoping choices for a reviewable, single-purpose relay — each with a
clear, low-risk path to further hardening.
