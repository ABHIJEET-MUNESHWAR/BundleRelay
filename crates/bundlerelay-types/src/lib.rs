//! `bundlerelay-types` — pure domain types for the BundleRelay service.
//!
//! No I/O, no frameworks: bundles, lamport/tip newtypes, the bundle status
//! lifecycle, and aggregate stats. Invariants (size limits, transaction counts)
//! are enforced at construction so illegal states are unrepresentable downstream.
#![forbid(unsafe_code)]

mod bundle;
mod error;
mod ids;
mod stats;

pub use bundle::{Bundle, BundleReceipt, BundleStatus, RejectReason, MAX_TRANSACTIONS_PER_BUNDLE};
pub use error::InvalidBundle;
pub use ids::{BundleId, Lamports, RawTransaction, Slot, MAX_TX_BYTES};
pub use stats::RelayStats;

/// Convenient glob import for downstream crates.
pub mod prelude {
    pub use crate::bundle::{
        Bundle, BundleReceipt, BundleStatus, RejectReason, MAX_TRANSACTIONS_PER_BUNDLE,
    };
    pub use crate::error::InvalidBundle;
    pub use crate::ids::{BundleId, Lamports, RawTransaction, Slot, MAX_TX_BYTES};
    pub use crate::stats::RelayStats;
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    fn tx(n: usize) -> RawTransaction {
        RawTransaction::new(vec![1u8; n]).expect("valid tx")
    }

    #[test]
    fn lamports_orders_and_displays() {
        assert!(Lamports::new(10) > Lamports::new(5));
        assert_eq!(Lamports::ZERO.as_u64(), 0);
        assert_eq!(
            Lamports::new(7).saturating_add(Lamports::new(3)),
            Lamports::new(10)
        );
        assert_eq!(Lamports::new(42).to_string(), "42 lamports");
    }

    #[test]
    fn raw_transaction_validates_size() {
        assert_eq!(
            RawTransaction::new(vec![]).unwrap_err(),
            InvalidBundle::EmptyTransaction
        );
        let oversize = RawTransaction::new(vec![0u8; MAX_TX_BYTES + 1]).unwrap_err();
        assert!(matches!(
            oversize,
            InvalidBundle::TransactionTooLarge { .. }
        ));
        assert!(RawTransaction::new(vec![0u8; MAX_TX_BYTES]).is_ok());
    }

    #[test]
    fn raw_transaction_base64_round_trips() {
        let original = tx(16);
        let encoded = original.to_base64();
        let decoded = RawTransaction::from_base64(&encoded).expect("decodes");
        assert_eq!(original, decoded);
        assert_eq!(
            RawTransaction::from_base64("not base64!!!").unwrap_err(),
            InvalidBundle::InvalidBase64
        );
    }

    #[test]
    fn bundle_new_enforces_count_bounds() {
        let now = Utc::now();
        assert_eq!(
            Bundle::new(vec![], Lamports::new(1), now).unwrap_err(),
            InvalidBundle::Empty
        );
        let too_many: Vec<_> = (0..MAX_TRANSACTIONS_PER_BUNDLE + 1)
            .map(|_| tx(8))
            .collect();
        assert!(matches!(
            Bundle::new(too_many, Lamports::new(1), now).unwrap_err(),
            InvalidBundle::TooManyTransactions { .. }
        ));
        let ok = Bundle::new(vec![tx(8), tx(8)], Lamports::new(5), now).expect("valid");
        assert_eq!(ok.transaction_count(), 2);
        assert_eq!(ok.total_bytes(), 16);
    }

    #[test]
    fn bundle_status_serializes_with_state_tag() {
        let json = serde_json::to_string(&BundleStatus::Forwarded { slot: 42 }).unwrap();
        assert_eq!(json, r#"{"state":"forwarded","slot":42}"#);
        assert_eq!(
            BundleStatus::Rejected {
                reason: RejectReason::TipTooLow
            }
            .kind(),
            "rejected"
        );
        assert!(BundleStatus::Landed { slot: 1 }.is_terminal());
        assert!(!BundleStatus::Received.is_terminal());
    }

    #[test]
    fn relay_stats_acceptance_rate() {
        let stats = RelayStats {
            received: 10,
            forwarded: 4,
            ..RelayStats::default()
        };
        assert!((stats.acceptance_rate() - 0.4).abs() < f64::EPSILON);
        assert_eq!(RelayStats::default().acceptance_rate(), 0.0);
    }

    #[test]
    fn receipt_from_bundle_starts_received() {
        let now = Utc::now();
        let bundle = Bundle::new(vec![tx(32)], Lamports::new(9), now).unwrap();
        let receipt = BundleReceipt::received(&bundle, now);
        assert_eq!(receipt.status, BundleStatus::Received);
        assert_eq!(receipt.transaction_count, 1);
        assert_eq!(receipt.total_bytes, 32);
        assert_eq!(receipt.tip, Lamports::new(9));
    }
}
