//! `bundlerelay-core` — the framework-free domain core for BundleRelay.
//!
//! Defines the [`RelayEngine`], its [`ports`], domain [`events`], and the
//! [`error`] types. Depends only on `bundlerelay-types` and
//! `bundlerelay-resilience` — never on web/db frameworks.
#![forbid(unsafe_code)]

pub mod config;
pub mod engine;
pub mod error;
pub mod events;
pub mod ports;

pub use config::RelayConfig;
pub use engine::{RelayDeps, RelayEngine};
pub use error::{CoreError, PortError};
pub use events::RelayEvent;
pub use ports::{
    BlockEngineClient, BundleRepository, BundleSimulator, Clock, EventSink, RelayEventStream,
    SimOutcome,
};

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::Mutex;

    use async_trait::async_trait;
    use chrono::{DateTime, TimeZone, Utc};

    use bundlerelay_types::{
        Bundle, BundleId, BundleReceipt, BundleStatus, Lamports, RawTransaction, RejectReason,
        RelayStats, Slot,
    };

    use crate::error::PortError;
    use crate::events::RelayEvent;
    use crate::ports::{
        BlockEngineClient, BundleRepository, BundleSimulator, Clock, EventSink, SimOutcome,
    };

    // --- hand-written fakes -------------------------------------------------

    #[derive(Default)]
    struct FakeRepo {
        rows: Mutex<Vec<BundleReceipt>>,
    }

    #[async_trait]
    impl BundleRepository for FakeRepo {
        async fn save(&self, receipt: BundleReceipt) -> Result<(), PortError> {
            self.rows.lock().unwrap().push(receipt);
            Ok(())
        }
        async fn update(&self, receipt: BundleReceipt) -> Result<(), PortError> {
            let mut rows = self.rows.lock().unwrap();
            if let Some(slot) = rows.iter_mut().find(|r| r.id == receipt.id) {
                *slot = receipt;
            } else {
                rows.push(receipt);
            }
            Ok(())
        }
        async fn get(&self, id: BundleId) -> Result<Option<BundleReceipt>, PortError> {
            Ok(self
                .rows
                .lock()
                .unwrap()
                .iter()
                .find(|r| r.id == id)
                .cloned())
        }
        async fn list_recent(&self, limit: usize) -> Result<Vec<BundleReceipt>, PortError> {
            let mut rows = self.rows.lock().unwrap().clone();
            rows.sort_by(|a, b| b.received_at.cmp(&a.received_at));
            rows.truncate(limit);
            Ok(rows)
        }
        async fn top_by_tip(&self, limit: usize) -> Result<Vec<BundleReceipt>, PortError> {
            let mut rows = self.rows.lock().unwrap().clone();
            rows.sort_by(|a, b| b.tip.cmp(&a.tip));
            rows.truncate(limit);
            Ok(rows)
        }
        async fn stats(&self) -> Result<RelayStats, PortError> {
            let rows = self.rows.lock().unwrap();
            let mut stats = RelayStats::default();
            // Count distinct bundles by latest status.
            let mut seen = std::collections::HashSet::new();
            for r in rows.iter() {
                if seen.insert(r.id) {
                    stats.received += 1;
                }
            }
            for r in rows.iter() {
                match r.status {
                    BundleStatus::Forwarded { .. } => stats.forwarded += 1,
                    BundleStatus::Rejected { .. } => stats.rejected += 1,
                    _ => {}
                }
            }
            Ok(stats)
        }
    }

    #[derive(Default)]
    struct FakeEvents {
        events: Mutex<Vec<RelayEvent>>,
    }

    #[async_trait]
    impl EventSink for FakeEvents {
        async fn publish(&self, event: RelayEvent) {
            self.events.lock().unwrap().push(event);
        }
    }

    struct FixedClock(DateTime<Utc>);
    impl Clock for FixedClock {
        fn now(&self) -> DateTime<Utc> {
            self.0
        }
    }

    // --- simple stub adapters ----------------------------------------------

    struct OkSimulator(u64);
    #[async_trait]
    impl BundleSimulator for OkSimulator {
        async fn simulate(&self, _bundle: &Bundle) -> Result<SimOutcome, PortError> {
            Ok(SimOutcome {
                compute_units: self.0,
            })
        }
    }

    struct FailingSimulator;
    #[async_trait]
    impl BundleSimulator for FailingSimulator {
        async fn simulate(&self, _bundle: &Bundle) -> Result<SimOutcome, PortError> {
            Err(PortError::Internal("boom".into()))
        }
    }

    struct OkEngine(u64);
    #[async_trait]
    impl BlockEngineClient for OkEngine {
        async fn forward(&self, _bundle: &Bundle) -> Result<Slot, PortError> {
            Ok(Slot::new(self.0))
        }
    }

    struct DownEngine;
    #[async_trait]
    impl BlockEngineClient for DownEngine {
        async fn forward(&self, _bundle: &Bundle) -> Result<Slot, PortError> {
            Err(PortError::Unavailable("down".into()))
        }
    }

    // --- helpers ------------------------------------------------------------

    fn ts() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 6, 21, 12, 0, 0).unwrap()
    }

    fn bundle(tip: u64) -> Bundle {
        let tx = RawTransaction::new(vec![7u8; 64]).unwrap();
        Bundle::new(vec![tx], Lamports::new(tip), ts()).unwrap()
    }

    fn engine_with(
        simulator: Arc<dyn BundleSimulator>,
        block_engine: Arc<dyn BlockEngineClient>,
        repo: Arc<FakeRepo>,
        events: Arc<FakeEvents>,
        config: RelayConfig,
    ) -> RelayEngine {
        let deps = Arc::new(RelayDeps {
            simulator,
            block_engine,
            repo,
            events,
            clock: Arc::new(FixedClock(ts())),
        });
        RelayEngine::new(deps, config)
    }

    #[tokio::test]
    async fn happy_path_forwards_and_emits_events() {
        let repo = Arc::new(FakeRepo::default());
        let events = Arc::new(FakeEvents::default());
        let engine = engine_with(
            Arc::new(OkSimulator(5_000)),
            Arc::new(OkEngine(123)),
            repo.clone(),
            events.clone(),
            RelayConfig::default(),
        );

        let receipt = engine.submit(bundle(10_000)).await.unwrap();
        assert_eq!(receipt.status, BundleStatus::Forwarded { slot: 123 });
        assert_eq!(receipt.compute_units, Some(5_000));
        assert_eq!(receipt.target_slot, Some(123));

        let kinds: Vec<_> = events
            .events
            .lock()
            .unwrap()
            .iter()
            .map(RelayEvent::kind)
            .collect();
        assert_eq!(kinds, vec!["received", "simulated", "forwarded"]);

        let stats = engine.stats().await.unwrap();
        assert_eq!(stats.received, 1);
        assert_eq!(stats.forwarded, 1);
    }

    #[tokio::test]
    async fn tip_below_floor_is_rejected_before_simulation() {
        let repo = Arc::new(FakeRepo::default());
        let events = Arc::new(FakeEvents::default());
        let engine = engine_with(
            Arc::new(FailingSimulator), // would fail if called
            Arc::new(OkEngine(1)),
            repo.clone(),
            events.clone(),
            RelayConfig::default(),
        );

        let receipt = engine.submit(bundle(10)).await.unwrap();
        assert_eq!(
            receipt.status,
            BundleStatus::Rejected {
                reason: RejectReason::TipTooLow
            }
        );
        let kinds: Vec<_> = events
            .events
            .lock()
            .unwrap()
            .iter()
            .map(RelayEvent::kind)
            .collect();
        assert_eq!(kinds, vec!["received", "rejected"]);
    }

    #[tokio::test]
    async fn simulation_failure_is_rejected() {
        let repo = Arc::new(FakeRepo::default());
        let events = Arc::new(FakeEvents::default());
        let engine = engine_with(
            Arc::new(FailingSimulator),
            Arc::new(OkEngine(1)),
            repo.clone(),
            events.clone(),
            RelayConfig::default(),
        );

        let receipt = engine.submit(bundle(10_000)).await.unwrap();
        assert_eq!(
            receipt.status,
            BundleStatus::Rejected {
                reason: RejectReason::SimulationFailed
            }
        );
    }

    #[tokio::test]
    async fn block_engine_down_rejects_as_unavailable_and_trips_breaker() {
        let repo = Arc::new(FakeRepo::default());
        let events = Arc::new(FakeEvents::default());
        // Threshold low so the 3 forward attempts trip the breaker.
        let config = RelayConfig {
            forward_attempts: 3,
            forward_backoff: std::time::Duration::from_millis(0),
            breaker: bundlerelay_resilience::CircuitBreakerConfig {
                failure_threshold: 3,
                ..bundlerelay_resilience::CircuitBreakerConfig::default()
            },
            ..RelayConfig::default()
        };
        let engine = engine_with(
            Arc::new(OkSimulator(1_000)),
            Arc::new(DownEngine),
            repo.clone(),
            events.clone(),
            config,
        );

        let receipt = engine.submit(bundle(10_000)).await.unwrap();
        assert_eq!(
            receipt.status,
            BundleStatus::Rejected {
                reason: RejectReason::BlockEngineUnavailable
            }
        );
        assert_eq!(engine.breaker_state(), "open");
    }

    #[tokio::test]
    async fn get_and_recent_round_trip() {
        let repo = Arc::new(FakeRepo::default());
        let events = Arc::new(FakeEvents::default());
        let engine = engine_with(
            Arc::new(OkSimulator(1_000)),
            Arc::new(OkEngine(7)),
            repo.clone(),
            events.clone(),
            RelayConfig::default(),
        );

        let receipt = engine.submit(bundle(10_000)).await.unwrap();
        let fetched = engine.get(receipt.id).await.unwrap().unwrap();
        assert_eq!(fetched.id, receipt.id);
        let recent = engine.recent(10).await.unwrap();
        assert_eq!(recent.len(), 1);
        let top = engine.top_by_tip(10).await.unwrap();
        assert_eq!(top.len(), 1);
    }
}
