//! Aggregate relay counters.

use serde::{Deserialize, Serialize};

/// Aggregate counts over all processed bundles (a read-model projection).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelayStats {
    /// Bundles accepted for processing.
    pub received: u64,
    /// Bundles that simulated successfully.
    pub simulated: u64,
    /// Bundles forwarded to the block engine.
    pub forwarded: u64,
    /// Bundles confirmed landed.
    pub landed: u64,
    /// Bundles rejected at any stage.
    pub rejected: u64,
}

impl RelayStats {
    /// Fraction of received bundles that were forwarded (0.0 when none received).
    #[must_use]
    pub fn acceptance_rate(&self) -> f64 {
        if self.received == 0 {
            0.0
        } else {
            self.forwarded as f64 / self.received as f64
        }
    }
}
