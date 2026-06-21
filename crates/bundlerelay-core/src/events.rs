//! Domain events emitted as a bundle moves through the relay.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use bundlerelay_types::{BundleId, Lamports, RejectReason};

/// An event published by the engine on each state transition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum RelayEvent {
    /// A bundle was accepted for processing.
    Received {
        id: BundleId,
        tip: Lamports,
        transaction_count: usize,
        at: DateTime<Utc>,
    },
    /// A bundle simulated successfully.
    Simulated {
        id: BundleId,
        compute_units: u64,
        at: DateTime<Utc>,
    },
    /// A bundle was forwarded to the block engine.
    Forwarded {
        id: BundleId,
        slot: u64,
        at: DateTime<Utc>,
    },
    /// A bundle was rejected.
    Rejected {
        id: BundleId,
        reason: RejectReason,
        at: DateTime<Utc>,
    },
}

impl RelayEvent {
    /// The bundle this event concerns.
    #[must_use]
    pub fn id(&self) -> BundleId {
        match self {
            Self::Received { id, .. }
            | Self::Simulated { id, .. }
            | Self::Forwarded { id, .. }
            | Self::Rejected { id, .. } => *id,
        }
    }

    /// A short, stable label for the event kind.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Received { .. } => "received",
            Self::Simulated { .. } => "simulated",
            Self::Forwarded { .. } => "forwarded",
            Self::Rejected { .. } => "rejected",
        }
    }
}
