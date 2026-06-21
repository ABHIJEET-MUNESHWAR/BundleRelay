//! Engine configuration.

use std::time::Duration;

use bundlerelay_resilience::CircuitBreakerConfig;
use bundlerelay_types::Lamports;

/// Tuning for the [`crate::RelayEngine`].
#[derive(Debug, Clone)]
pub struct RelayConfig {
    /// Minimum tip required to accept a bundle.
    pub min_tip: Lamports,
    /// Deadline for a single simulation call.
    pub simulate_timeout: Duration,
    /// Deadline for a single forward attempt.
    pub forward_timeout: Duration,
    /// Number of forward attempts before giving up (at least 1).
    pub forward_attempts: u32,
    /// Backoff between forward attempts.
    pub forward_backoff: Duration,
    /// Circuit-breaker configuration for the block-engine dependency.
    pub breaker: CircuitBreakerConfig,
    /// Token-bucket capacity (burst size) for inbound bundles.
    pub rate_limit_capacity: u32,
    /// Sustained inbound bundle rate (tokens per second).
    pub rate_limit_per_sec: f64,
}

impl Default for RelayConfig {
    fn default() -> Self {
        Self {
            min_tip: Lamports::new(1_000),
            simulate_timeout: Duration::from_millis(200),
            forward_timeout: Duration::from_millis(500),
            forward_attempts: 3,
            forward_backoff: Duration::from_millis(20),
            breaker: CircuitBreakerConfig::default(),
            rate_limit_capacity: 200,
            rate_limit_per_sec: 200.0,
        }
    }
}
