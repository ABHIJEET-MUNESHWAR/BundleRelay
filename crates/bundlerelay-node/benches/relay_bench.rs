//! Criterion benchmark: end-to-end engine throughput over the simulated adapters.
//!
//! Isolates the relay pipeline cost (validation, rate limiting, circuit
//! breaking, simulation, forwarding, event publication, and read-model writes)
//! from real network/validator cost by using the in-process simulators, so
//! regressions in the engine hot path are visible independent of I/O noise.

use std::sync::Arc;

use criterion::{criterion_group, criterion_main, BatchSize, Criterion};
use pprof::criterion::{Output, PProfProfiler};

use bundlerelay_core::{RelayConfig, RelayDeps, RelayEngine};
use bundlerelay_infra::{
    BroadcastEventSink, MemoryBundleRepository, SimBlockEngine, SimBundleSimulator, SystemClock,
};
use bundlerelay_types::{Bundle, Lamports, RawTransaction};

fn sim_engine() -> RelayEngine {
    let events = Arc::new(BroadcastEventSink::default());
    let deps = Arc::new(RelayDeps {
        simulator: Arc::new(SimBundleSimulator::new()),
        block_engine: Arc::new(SimBlockEngine::new(1)),
        repo: Arc::new(MemoryBundleRepository::new()),
        events,
        clock: Arc::new(SystemClock),
    });
    RelayEngine::new(deps, RelayConfig::default())
}

fn make_bundle() -> Bundle {
    let tx = RawTransaction::new(vec![7u8; 256]).expect("tx");
    Bundle::new(vec![tx], Lamports::new(50_000), chrono::Utc::now()).expect("bundle")
}

fn bench_submit(c: &mut Criterion) {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    let engine = sim_engine();

    c.bench_function("submit_single_bundle", |b| {
        b.iter_batched(
            make_bundle,
            |bundle| rt.block_on(async { engine.submit(bundle).await.unwrap() }),
            BatchSize::SmallInput,
        );
    });
}

criterion_group! {
    name = benches;
    config = Criterion::default().with_profiler(PProfProfiler::new(1_000, Output::Flamegraph(None)));
    targets = bench_submit
}
criterion_main!(benches);
