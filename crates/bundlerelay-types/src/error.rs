//! Structural validation errors for submitted bundles.

use thiserror::Error;

/// Why a submitted bundle (or one of its transactions) is structurally invalid.
///
/// These are *construction-time* failures detected by [`crate::Bundle::new`] and
/// [`crate::RawTransaction::new`] — distinct from runtime rejections
/// (simulation, rate limiting, …) which are modeled by [`crate::RejectReason`].
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum InvalidBundle {
    /// A bundle must carry at least one transaction.
    #[error("bundle must contain at least one transaction")]
    Empty,

    /// A bundle exceeded the maximum transaction count.
    #[error("bundle has {count} transactions but the maximum is {max}")]
    TooManyTransactions { count: usize, max: usize },

    /// A transaction payload was empty.
    #[error("transaction payload must not be empty")]
    EmptyTransaction,

    /// A transaction payload exceeded the packet MTU.
    #[error("transaction is {size} bytes but the maximum is {max}")]
    TransactionTooLarge { size: usize, max: usize },

    /// A transaction string was not valid base64.
    #[error("transaction is not valid base64")]
    InvalidBase64,
}
