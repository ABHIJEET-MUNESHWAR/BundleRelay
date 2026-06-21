//! Ports: the trait boundaries the engine depends on (dependency inversion).
//!
//! Adapters in `bundlerelay-infra` implement these; tests use `mockall` doubles
//! or hand-written fakes.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use futures::stream::BoxStream;

use bundlerelay_types::{Bundle, BundleId, BundleReceipt, RelayStats, Slot};

use crate::error::PortError;
use crate::events::RelayEvent;

#[cfg(test)]
use mockall::automock;

/// The result of simulating a bundle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SimOutcome {
    /// Estimated compute units consumed.
    pub compute_units: u64,
}

/// Simulates a bundle to estimate cost and detect failures before forwarding.
#[cfg_attr(test, automock)]
#[async_trait]
pub trait BundleSimulator: Send + Sync {
    /// Simulate `bundle`, returning its cost or a [`PortError`].
    async fn simulate(&self, bundle: &Bundle) -> Result<SimOutcome, PortError>;
}

/// Forwards an accepted bundle to the downstream block engine.
#[cfg_attr(test, automock)]
#[async_trait]
pub trait BlockEngineClient: Send + Sync {
    /// Forward `bundle`, returning the target slot or a [`PortError`].
    async fn forward(&self, bundle: &Bundle) -> Result<Slot, PortError>;
}

/// Persists and queries bundle receipts (the read model).
#[cfg_attr(test, automock)]
#[async_trait]
pub trait BundleRepository: Send + Sync {
    /// Insert a new receipt.
    async fn save(&self, receipt: BundleReceipt) -> Result<(), PortError>;
    /// Replace an existing receipt (by id).
    async fn update(&self, receipt: BundleReceipt) -> Result<(), PortError>;
    /// Fetch a receipt by id.
    async fn get(&self, id: BundleId) -> Result<Option<BundleReceipt>, PortError>;
    /// Most recently received receipts, newest first.
    async fn list_recent(&self, limit: usize) -> Result<Vec<BundleReceipt>, PortError>;
    /// Receipts ordered by descending tip (the auction view).
    async fn top_by_tip(&self, limit: usize) -> Result<Vec<BundleReceipt>, PortError>;
    /// Aggregate counters.
    async fn stats(&self) -> Result<RelayStats, PortError>;
}

/// Publishes domain events to interested subscribers.
#[cfg_attr(test, automock)]
#[async_trait]
pub trait EventSink: Send + Sync {
    /// Publish a single event (best-effort; never blocks the caller).
    async fn publish(&self, event: RelayEvent);
}

/// A wall-clock source (synchronous), injectable for deterministic tests.
#[cfg_attr(test, automock)]
pub trait Clock: Send + Sync {
    /// The current UTC time.
    fn now(&self) -> DateTime<Utc>;
}

/// A subscribable stream of events (used by the GraphQL subscription).
pub trait RelayEventStream: Send + Sync {
    /// Subscribe to all future events.
    fn subscribe(&self) -> BoxStream<'static, RelayEvent>;
}
