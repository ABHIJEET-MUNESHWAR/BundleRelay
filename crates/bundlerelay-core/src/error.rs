//! Error types for the domain core.

use bundlerelay_types::InvalidBundle;
use thiserror::Error;

/// A failure crossing a port (adapter) boundary.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum PortError {
    /// The dependency is unreachable or refused the request.
    #[error("dependency unavailable: {0}")]
    Unavailable(String),

    /// The dependency did not respond within its deadline.
    #[error("operation timed out")]
    Timeout,

    /// An unexpected internal failure in the adapter.
    #[error("internal error: {0}")]
    Internal(String),
}

impl PortError {
    /// Whether a retry could plausibly succeed.
    #[must_use]
    pub fn is_retryable(&self) -> bool {
        matches!(self, Self::Unavailable(_) | Self::Timeout)
    }
}

/// The top-level error surfaced by the engine.
///
/// Note: a *rejected* bundle is **not** an error — it is a valid business outcome
/// recorded on the receipt. `CoreError` is reserved for infrastructure faults
/// (e.g. the repository failing) and structurally invalid input.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum CoreError {
    /// The submitted bundle was structurally invalid.
    #[error("invalid bundle: {0}")]
    Invalid(#[from] InvalidBundle),

    /// A dependency (repository, etc.) failed.
    #[error(transparent)]
    Port(#[from] PortError),
}
