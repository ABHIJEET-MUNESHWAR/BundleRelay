//! Simulated [`BundleSimulator`] and [`BlockEngineClient`] adapters.
//!
//! These deterministic fakes let the node run end-to-end without a real
//! validator or block engine. The block engine supports `flaky` and `down`
//! modes so the resilience layer (retries + circuit breaker) can be exercised.
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use async_trait::async_trait;

use bundlerelay_core::{BlockEngineClient, BundleSimulator, PortError, SimOutcome};
use bundlerelay_types::{Bundle, Slot};

/// Deterministic simulator: compute units scale with the bundle's byte size.
#[derive(Debug, Clone, Default)]
pub struct SimBundleSimulator {
    fail: bool,
}

impl SimBundleSimulator {
    /// A simulator that always succeeds.
    #[must_use]
    pub fn new() -> Self {
        Self { fail: false }
    }

    /// A simulator that always reports failure (for negative-path tests).
    #[must_use]
    pub fn failing() -> Self {
        Self { fail: true }
    }
}

#[async_trait]
impl BundleSimulator for SimBundleSimulator {
    async fn simulate(&self, bundle: &Bundle) -> Result<SimOutcome, PortError> {
        if self.fail {
            return Err(PortError::Internal("simulation failed".into()));
        }
        let compute_units = 1_000 + (bundle.total_bytes() as u64) * 10;
        Ok(SimOutcome { compute_units })
    }
}

/// Simulated block engine that assigns monotonically increasing slots.
///
/// * `new(start)` — always succeeds.
/// * `flaky(start, n)` — fails the first `n` forwards (transient), then succeeds.
/// * `down()` — always fails as `Unavailable` (trips the circuit breaker).
#[derive(Debug)]
pub struct SimBlockEngine {
    next_slot: AtomicU64,
    fail_first: AtomicU32,
    always_fail: bool,
}

impl SimBlockEngine {
    /// Engine that always succeeds, starting at `start_slot`.
    #[must_use]
    pub fn new(start_slot: u64) -> Self {
        Self {
            next_slot: AtomicU64::new(start_slot),
            fail_first: AtomicU32::new(0),
            always_fail: false,
        }
    }

    /// Engine that fails the first `fail_first` calls, then succeeds.
    #[must_use]
    pub fn flaky(start_slot: u64, fail_first: u32) -> Self {
        Self {
            next_slot: AtomicU64::new(start_slot),
            fail_first: AtomicU32::new(fail_first),
            always_fail: false,
        }
    }

    /// Engine that always reports `Unavailable`.
    #[must_use]
    pub fn down() -> Self {
        Self {
            next_slot: AtomicU64::new(0),
            fail_first: AtomicU32::new(0),
            always_fail: true,
        }
    }
}

impl Default for SimBlockEngine {
    fn default() -> Self {
        Self::new(1)
    }
}

#[async_trait]
impl BlockEngineClient for SimBlockEngine {
    async fn forward(&self, _bundle: &Bundle) -> Result<Slot, PortError> {
        if self.always_fail {
            return Err(PortError::Unavailable("block engine down".into()));
        }
        if self.fail_first.load(Ordering::SeqCst) > 0 {
            self.fail_first.fetch_sub(1, Ordering::SeqCst);
            return Err(PortError::Unavailable(
                "transient block engine error".into(),
            ));
        }
        let slot = self.next_slot.fetch_add(1, Ordering::SeqCst);
        Ok(Slot::new(slot))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bundlerelay_types::{Lamports, RawTransaction};

    fn bundle() -> Bundle {
        let tx = RawTransaction::new(vec![3u8; 100]).unwrap();
        Bundle::new(vec![tx], Lamports::new(10_000), chrono::Utc::now()).unwrap()
    }

    #[tokio::test]
    async fn simulator_scales_with_size() {
        let sim = SimBundleSimulator::new();
        let out = sim.simulate(&bundle()).await.unwrap();
        assert!(out.compute_units > 1_000);
    }

    #[tokio::test]
    async fn failing_simulator_errors() {
        let sim = SimBundleSimulator::failing();
        assert!(sim.simulate(&bundle()).await.is_err());
    }

    #[tokio::test]
    async fn engine_assigns_increasing_slots() {
        let engine = SimBlockEngine::new(50);
        let a = engine.forward(&bundle()).await.unwrap();
        let b = engine.forward(&bundle()).await.unwrap();
        assert_eq!(a, Slot::new(50));
        assert_eq!(b, Slot::new(51));
    }

    #[tokio::test]
    async fn flaky_engine_fails_then_succeeds() {
        let engine = SimBlockEngine::flaky(10, 2);
        assert!(engine.forward(&bundle()).await.is_err());
        assert!(engine.forward(&bundle()).await.is_err());
        assert!(engine.forward(&bundle()).await.is_ok());
    }

    #[tokio::test]
    async fn down_engine_always_unavailable() {
        let engine = SimBlockEngine::down();
        let err = engine.forward(&bundle()).await.unwrap_err();
        assert!(err.is_retryable());
    }
}
