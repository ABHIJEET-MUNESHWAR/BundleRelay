//! `bundlerelay-infra` — concrete adapters for the BundleRelay core ports.
//!
//! Provides in-memory and simulated implementations so the service can run
//! end-to-end without external infrastructure:
//!
//! * [`SystemClock`] — wall-clock [`Clock`](bundlerelay_core::Clock).
//! * [`MemoryBundleRepository`] — in-memory bundle store.
//! * [`BroadcastEventSink`] — broadcast event bus + event stream.
//! * [`SimBundleSimulator`] / [`SimBlockEngine`] — deterministic simulators.
#![forbid(unsafe_code)]

mod clock;
mod events;
mod repo;
mod sim;

pub use clock::SystemClock;
pub use events::BroadcastEventSink;
pub use repo::MemoryBundleRepository;
pub use sim::{SimBlockEngine, SimBundleSimulator};

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use chrono::Utc;

    use bundlerelay_core::{RelayConfig, RelayDeps, RelayEngine};
    use bundlerelay_types::{Bundle, BundleStatus, Lamports, RawTransaction};

    use super::*;

    fn bundle(tip: u64) -> Bundle {
        let tx = RawTransaction::new(vec![5u8; 120]).unwrap();
        Bundle::new(vec![tx], Lamports::new(tip), Utc::now()).unwrap()
    }

    fn engine(
        block_engine: Arc<SimBlockEngine>,
        config: RelayConfig,
    ) -> (RelayEngine, Arc<MemoryBundleRepository>) {
        let repo = Arc::new(MemoryBundleRepository::new());
        let deps = Arc::new(RelayDeps {
            simulator: Arc::new(SimBundleSimulator::new()),
            block_engine,
            repo: repo.clone(),
            events: Arc::new(BroadcastEventSink::default()),
            clock: Arc::new(SystemClock),
        });
        (RelayEngine::new(deps, config), repo)
    }

    #[tokio::test]
    async fn end_to_end_forwards_via_sim_adapters() {
        let (engine, repo) = engine(Arc::new(SimBlockEngine::new(100)), RelayConfig::default());
        let receipt = engine.submit(bundle(50_000)).await.unwrap();
        assert!(matches!(receipt.status, BundleStatus::Forwarded { .. }));
        assert_eq!(repo.len(), 1);

        let stats = engine.stats().await.unwrap();
        assert_eq!(stats.received, 1);
        assert_eq!(stats.forwarded, 1);
    }

    #[tokio::test]
    async fn flaky_engine_recovers_within_retries() {
        let config = RelayConfig {
            forward_attempts: 5,
            forward_backoff: std::time::Duration::from_millis(0),
            ..RelayConfig::default()
        };
        let (engine, _repo) = engine(Arc::new(SimBlockEngine::flaky(200, 2)), config);
        let receipt = engine.submit(bundle(50_000)).await.unwrap();
        assert!(matches!(receipt.status, BundleStatus::Forwarded { .. }));
    }
}
