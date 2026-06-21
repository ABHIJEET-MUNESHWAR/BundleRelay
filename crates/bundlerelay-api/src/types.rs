//! GraphQL DTOs and conversions from domain types.
//!
//! The domain (`bundlerelay-core`/`bundlerelay-types`) stays free of
//! `async-graphql`; this module is the anti-corruption layer mapping receipts,
//! stats, and events onto the wire schema.
use async_graphql::{InputObject, SimpleObject};
use chrono::{DateTime, Utc};

use bundlerelay_core::RelayEvent;
use bundlerelay_types::{BundleId, BundleReceipt, BundleStatus, RelayStats};

/// Parameters for submitting a bundle.
#[derive(InputObject)]
pub struct BundleInput {
    /// Base64-encoded transactions, in execution order (1..=5).
    pub transactions_base64: Vec<String>,
    /// Tip offered to the block engine, in lamports.
    pub tip_lamports: u64,
}

/// A bundle receipt as exposed over GraphQL.
#[derive(SimpleObject, Clone, Debug)]
pub struct BundleReceiptObject {
    pub id: String,
    pub transaction_count: u32,
    pub total_bytes: u32,
    pub tip_lamports: u64,
    /// `received` / `simulated` / `forwarded` / `landed` / `rejected`.
    pub state: String,
    /// Machine-readable reason code when `state == "rejected"`.
    pub reject_reason: Option<String>,
    pub compute_units: Option<u64>,
    pub target_slot: Option<u64>,
    pub received_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl From<&BundleReceipt> for BundleReceiptObject {
    fn from(r: &BundleReceipt) -> Self {
        let reject_reason = match r.status {
            BundleStatus::Rejected { reason } => Some(reason.code().to_string()),
            _ => None,
        };
        Self {
            id: r.id.to_string(),
            transaction_count: r.transaction_count as u32,
            total_bytes: r.total_bytes as u32,
            tip_lamports: r.tip.as_u64(),
            state: r.status.kind().to_string(),
            reject_reason,
            compute_units: r.compute_units,
            target_slot: r.target_slot,
            received_at: r.received_at,
            updated_at: r.updated_at,
        }
    }
}

/// Aggregate relay statistics.
#[derive(SimpleObject, Clone, Copy, Debug)]
pub struct RelayStatsObject {
    pub received: u64,
    pub simulated: u64,
    pub forwarded: u64,
    pub landed: u64,
    pub rejected: u64,
    /// Fraction of received bundles that were forwarded (0.0..=1.0).
    pub acceptance_rate: f64,
}

impl From<RelayStats> for RelayStatsObject {
    fn from(s: RelayStats) -> Self {
        Self {
            received: s.received,
            simulated: s.simulated,
            forwarded: s.forwarded,
            landed: s.landed,
            rejected: s.rejected,
            acceptance_rate: s.acceptance_rate(),
        }
    }
}

/// A relay lifecycle event delivered over the subscription (flattened union).
#[derive(SimpleObject, Clone, Debug)]
pub struct RelayEventObject {
    /// `received` / `simulated` / `forwarded` / `rejected`.
    pub kind: String,
    pub bundle_id: String,
    pub tip_lamports: Option<u64>,
    pub transaction_count: Option<u32>,
    pub compute_units: Option<u64>,
    pub slot: Option<u64>,
    pub reject_reason: Option<String>,
    pub at: DateTime<Utc>,
}

impl From<RelayEvent> for RelayEventObject {
    fn from(ev: RelayEvent) -> Self {
        let base = |kind: &str, id: BundleId, at: DateTime<Utc>| RelayEventObject {
            kind: kind.to_string(),
            bundle_id: id.to_string(),
            tip_lamports: None,
            transaction_count: None,
            compute_units: None,
            slot: None,
            reject_reason: None,
            at,
        };
        match ev {
            RelayEvent::Received {
                id,
                tip,
                transaction_count,
                at,
            } => RelayEventObject {
                tip_lamports: Some(tip.as_u64()),
                transaction_count: Some(transaction_count as u32),
                ..base("received", id, at)
            },
            RelayEvent::Simulated {
                id,
                compute_units,
                at,
            } => RelayEventObject {
                compute_units: Some(compute_units),
                ..base("simulated", id, at)
            },
            RelayEvent::Forwarded { id, slot, at } => RelayEventObject {
                slot: Some(slot),
                ..base("forwarded", id, at)
            },
            RelayEvent::Rejected { id, reason, at } => RelayEventObject {
                reject_reason: Some(reason.code().to_string()),
                ..base("rejected", id, at)
            },
        }
    }
}
