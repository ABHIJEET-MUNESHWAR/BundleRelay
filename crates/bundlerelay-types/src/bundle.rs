//! The [`Bundle`] aggregate and its lifecycle ([`BundleStatus`], [`BundleReceipt`]).

use std::fmt;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::error::InvalidBundle;
use crate::ids::{BundleId, Lamports, RawTransaction};

/// Maximum number of transactions in one bundle (Jito's atomic-bundle limit).
pub const MAX_TRANSACTIONS_PER_BUNDLE: usize = 5;

/// An atomic, ordered set of transactions submitted by a searcher, with a tip.
///
/// Bundles are all-or-nothing: either every transaction lands in the given order
/// within a single slot, or none do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bundle {
    /// Server-assigned identifier.
    pub id: BundleId,
    /// Ordered transactions (1..=[`MAX_TRANSACTIONS_PER_BUNDLE`]).
    pub transactions: Vec<RawTransaction>,
    /// Tip offered to the block engine / validator.
    pub tip: Lamports,
    /// When the relay received the bundle.
    pub received_at: DateTime<Utc>,
}

impl Bundle {
    /// Validate and construct a bundle, assigning a fresh [`BundleId`].
    ///
    /// # Errors
    /// [`InvalidBundle::Empty`] when there are no transactions, or
    /// [`InvalidBundle::TooManyTransactions`] when over the limit.
    pub fn new(
        transactions: Vec<RawTransaction>,
        tip: Lamports,
        received_at: DateTime<Utc>,
    ) -> Result<Self, InvalidBundle> {
        if transactions.is_empty() {
            return Err(InvalidBundle::Empty);
        }
        if transactions.len() > MAX_TRANSACTIONS_PER_BUNDLE {
            return Err(InvalidBundle::TooManyTransactions {
                count: transactions.len(),
                max: MAX_TRANSACTIONS_PER_BUNDLE,
            });
        }
        Ok(Self {
            id: BundleId::generate(),
            transactions,
            tip,
            received_at,
        })
    }

    /// Number of transactions in the bundle.
    #[must_use]
    pub fn transaction_count(&self) -> usize {
        self.transactions.len()
    }

    /// Total serialized size across all transactions.
    #[must_use]
    pub fn total_bytes(&self) -> usize {
        self.transactions.iter().map(RawTransaction::len).sum()
    }
}

/// Why a bundle was rejected at runtime (as opposed to structural [`InvalidBundle`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RejectReason {
    /// Bundle carried no transactions.
    Empty,
    /// Bundle exceeded the transaction limit.
    TooManyTransactions,
    /// Tip was below the configured floor.
    TipTooLow,
    /// Simulation reported the bundle would fail.
    SimulationFailed,
    /// The downstream block engine was unreachable.
    BlockEngineUnavailable,
    /// The relay's rate limit was exhausted.
    RateLimited,
    /// The block-engine circuit breaker was open.
    CircuitOpen,
    /// The bundle's time-to-live elapsed before forwarding.
    Expired,
    /// An unexpected internal error.
    Internal,
}

impl RejectReason {
    /// A stable, machine-readable snake_case code for this reason.
    ///
    /// Unlike [`Display`](fmt::Display) (which is human-facing), `code` is part
    /// of the API contract and must remain stable for clients.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Empty => "empty",
            Self::TooManyTransactions => "too_many_transactions",
            Self::TipTooLow => "tip_too_low",
            Self::SimulationFailed => "simulation_failed",
            Self::BlockEngineUnavailable => "block_engine_unavailable",
            Self::RateLimited => "rate_limited",
            Self::CircuitOpen => "circuit_open",
            Self::Expired => "expired",
            Self::Internal => "internal",
        }
    }
}

impl fmt::Display for RejectReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::Empty => "empty bundle",
            Self::TooManyTransactions => "too many transactions",
            Self::TipTooLow => "tip below floor",
            Self::SimulationFailed => "simulation failed",
            Self::BlockEngineUnavailable => "block engine unavailable",
            Self::RateLimited => "rate limited",
            Self::CircuitOpen => "circuit breaker open",
            Self::Expired => "bundle expired",
            Self::Internal => "internal error",
        };
        f.write_str(text)
    }
}

/// The lifecycle state of a bundle as it moves through the relay.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum BundleStatus {
    /// Accepted and queued, not yet simulated.
    Received,
    /// Simulated successfully with the given compute-unit estimate.
    Simulated { compute_units: u64 },
    /// Forwarded to the block engine, targeting the given slot.
    Forwarded { slot: u64 },
    /// Confirmed landed on-chain at the given slot.
    Landed { slot: u64 },
    /// Rejected for the given reason.
    Rejected { reason: RejectReason },
}

impl BundleStatus {
    /// A short, stable label for logs/metrics.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Received => "received",
            Self::Simulated { .. } => "simulated",
            Self::Forwarded { .. } => "forwarded",
            Self::Landed { .. } => "landed",
            Self::Rejected { .. } => "rejected",
        }
    }

    /// Whether this is a terminal state (no further transitions expected).
    #[must_use]
    pub fn is_terminal(&self) -> bool {
        matches!(self, Self::Landed { .. } | Self::Rejected { .. })
    }
}

/// A persisted, queryable record of a bundle's current state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BundleReceipt {
    /// Bundle identifier.
    pub id: BundleId,
    /// Number of transactions.
    pub transaction_count: usize,
    /// Total serialized bytes.
    pub total_bytes: usize,
    /// Tip offered.
    pub tip: Lamports,
    /// Current lifecycle state.
    pub status: BundleStatus,
    /// Simulated compute units, once known.
    pub compute_units: Option<u64>,
    /// Target/landed slot, once known.
    pub target_slot: Option<u64>,
    /// When the relay received the bundle.
    pub received_at: DateTime<Utc>,
    /// When the record was last updated.
    pub updated_at: DateTime<Utc>,
}

impl BundleReceipt {
    /// Build the initial `Received` receipt for a freshly accepted bundle.
    #[must_use]
    pub fn received(bundle: &Bundle, now: DateTime<Utc>) -> Self {
        Self {
            id: bundle.id,
            transaction_count: bundle.transaction_count(),
            total_bytes: bundle.total_bytes(),
            tip: bundle.tip,
            status: BundleStatus::Received,
            compute_units: None,
            target_slot: None,
            received_at: bundle.received_at,
            updated_at: now,
        }
    }
}
