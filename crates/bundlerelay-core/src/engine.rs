//! The [`RelayEngine`]: the bundle-processing pipeline and read queries.

use std::sync::Arc;

use bundlerelay_resilience::{with_timeout, CircuitBreaker, RateLimiter};
use bundlerelay_types::{
    Bundle, BundleId, BundleReceipt, BundleStatus, RejectReason, RelayStats, Slot,
};

use crate::config::RelayConfig;
use crate::error::{CoreError, PortError};
use crate::events::RelayEvent;
use crate::ports::{BlockEngineClient, BundleRepository, BundleSimulator, Clock, EventSink};

/// The adapters the engine depends on, injected at the composition root.
pub struct RelayDeps {
    /// Pre-flight bundle simulator.
    pub simulator: Arc<dyn BundleSimulator>,
    /// Downstream block engine.
    pub block_engine: Arc<dyn BlockEngineClient>,
    /// Receipt store / read model.
    pub repo: Arc<dyn BundleRepository>,
    /// Event publisher.
    pub events: Arc<dyn EventSink>,
    /// Wall clock.
    pub clock: Arc<dyn Clock>,
}

/// Orchestrates bundle processing with rate limiting and circuit breaking.
///
/// `Clone` is cheap (all state is behind `Arc`), so the engine can be shared
/// across request handlers.
#[derive(Clone)]
pub struct RelayEngine {
    deps: Arc<RelayDeps>,
    config: RelayConfig,
    breaker: Arc<CircuitBreaker>,
    limiter: Arc<RateLimiter>,
}

impl RelayEngine {
    /// Construct an engine from its dependencies and configuration.
    #[must_use]
    pub fn new(deps: Arc<RelayDeps>, config: RelayConfig) -> Self {
        let breaker = Arc::new(CircuitBreaker::new(config.breaker));
        let limiter = Arc::new(RateLimiter::new(
            config.rate_limit_capacity,
            config.rate_limit_per_sec,
        ));
        Self {
            deps,
            config,
            breaker,
            limiter,
        }
    }

    /// The current circuit-breaker state (`closed` / `open` / `half_open`).
    #[must_use]
    pub fn breaker_state(&self) -> &'static str {
        self.breaker.state_name()
    }

    /// Submit a bundle through the full pipeline.
    ///
    /// Returns the final [`BundleReceipt`] — including for *rejected* bundles,
    /// which are a normal outcome. `Err` is reserved for repository faults.
    ///
    /// # Errors
    /// [`CoreError::Port`] when the repository fails.
    pub async fn submit(&self, bundle: Bundle) -> Result<BundleReceipt, CoreError> {
        let now = self.deps.clock.now();
        let mut receipt = BundleReceipt::received(&bundle, now);
        self.deps.repo.save(receipt.clone()).await?;
        self.deps
            .events
            .publish(RelayEvent::Received {
                id: bundle.id,
                tip: bundle.tip,
                transaction_count: bundle.transaction_count(),
                at: now,
            })
            .await;
        metrics::counter!("bundlerelay_received_total").increment(1);

        // 1. Economic floor.
        if bundle.tip < self.config.min_tip {
            return self.reject(receipt, RejectReason::TipTooLow).await;
        }
        // 2. Inbound rate limit (protect ourselves).
        if !self.limiter.try_acquire() {
            return self.reject(receipt, RejectReason::RateLimited).await;
        }
        // 3. Fast-fail if the downstream breaker is open (don't waste a sim).
        if !self.breaker.is_call_permitted() {
            return self.reject(receipt, RejectReason::CircuitOpen).await;
        }

        // 4. Simulate.
        let sim = match with_timeout(
            self.config.simulate_timeout,
            self.deps.simulator.simulate(&bundle),
        )
        .await
        {
            Ok(Ok(outcome)) => outcome,
            Ok(Err(_)) | Err(_) => {
                return self.reject(receipt, RejectReason::SimulationFailed).await
            }
        };
        receipt.compute_units = Some(sim.compute_units);
        receipt.status = BundleStatus::Simulated {
            compute_units: sim.compute_units,
        };
        receipt.updated_at = self.deps.clock.now();
        self.deps.repo.update(receipt.clone()).await?;
        self.deps
            .events
            .publish(RelayEvent::Simulated {
                id: bundle.id,
                compute_units: sim.compute_units,
                at: receipt.updated_at,
            })
            .await;
        metrics::counter!("bundlerelay_simulated_total").increment(1);

        // 5. Forward with timeout + retry, guarded by the breaker.
        match self.forward_with_resilience(&bundle).await {
            Ok(slot) => {
                receipt.target_slot = Some(slot.as_u64());
                receipt.status = BundleStatus::Forwarded {
                    slot: slot.as_u64(),
                };
                receipt.updated_at = self.deps.clock.now();
                self.deps.repo.update(receipt.clone()).await?;
                self.deps
                    .events
                    .publish(RelayEvent::Forwarded {
                        id: bundle.id,
                        slot: slot.as_u64(),
                        at: receipt.updated_at,
                    })
                    .await;
                metrics::counter!("bundlerelay_forwarded_total").increment(1);
                Ok(receipt)
            }
            Err(reason) => self.reject(receipt, reason).await,
        }
    }

    async fn forward_with_resilience(&self, bundle: &Bundle) -> Result<Slot, RejectReason> {
        let attempts = self.config.forward_attempts.max(1);
        let mut last = RejectReason::BlockEngineUnavailable;
        for attempt in 0..attempts {
            if !self.breaker.is_call_permitted() {
                return Err(RejectReason::CircuitOpen);
            }
            match with_timeout(
                self.config.forward_timeout,
                self.deps.block_engine.forward(bundle),
            )
            .await
            {
                Ok(Ok(slot)) => {
                    self.breaker.on_success();
                    return Ok(slot);
                }
                Ok(Err(err)) => {
                    self.breaker.on_failure();
                    last = reason_for(&err);
                    if !err.is_retryable() {
                        return Err(last);
                    }
                }
                Err(_timeout) => {
                    self.breaker.on_failure();
                    last = RejectReason::BlockEngineUnavailable;
                }
            }
            if attempt + 1 < attempts {
                tokio::time::sleep(self.config.forward_backoff).await;
            }
        }
        Err(last)
    }

    async fn reject(
        &self,
        mut receipt: BundleReceipt,
        reason: RejectReason,
    ) -> Result<BundleReceipt, CoreError> {
        receipt.status = BundleStatus::Rejected { reason };
        receipt.updated_at = self.deps.clock.now();
        self.deps.repo.update(receipt.clone()).await?;
        self.deps
            .events
            .publish(RelayEvent::Rejected {
                id: receipt.id,
                reason,
                at: receipt.updated_at,
            })
            .await;
        metrics::counter!("bundlerelay_rejected_total").increment(1);
        Ok(receipt)
    }

    /// Fetch a receipt by id.
    ///
    /// # Errors
    /// [`CoreError::Port`] on repository failure.
    pub async fn get(&self, id: BundleId) -> Result<Option<BundleReceipt>, CoreError> {
        Ok(self.deps.repo.get(id).await?)
    }

    /// Most recent receipts, newest first.
    ///
    /// # Errors
    /// [`CoreError::Port`] on repository failure.
    pub async fn recent(&self, limit: usize) -> Result<Vec<BundleReceipt>, CoreError> {
        Ok(self.deps.repo.list_recent(limit).await?)
    }

    /// Receipts ordered by descending tip (the auction view).
    ///
    /// # Errors
    /// [`CoreError::Port`] on repository failure.
    pub async fn top_by_tip(&self, limit: usize) -> Result<Vec<BundleReceipt>, CoreError> {
        Ok(self.deps.repo.top_by_tip(limit).await?)
    }

    /// Aggregate relay statistics.
    ///
    /// # Errors
    /// [`CoreError::Port`] on repository failure.
    pub async fn stats(&self) -> Result<RelayStats, CoreError> {
        Ok(self.deps.repo.stats().await?)
    }
}

fn reason_for(err: &PortError) -> RejectReason {
    match err {
        PortError::Timeout | PortError::Unavailable(_) => RejectReason::BlockEngineUnavailable,
        PortError::Internal(_) => RejectReason::Internal,
    }
}
