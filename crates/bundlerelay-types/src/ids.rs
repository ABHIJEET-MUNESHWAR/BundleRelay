//! Identifier and quantity newtypes that push invariants to the type system.

use std::fmt;

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::InvalidBundle;

/// Maximum serialized transaction size in bytes (Solana packet MTU).
pub const MAX_TX_BYTES: usize = 1232;

/// A lamport amount (1 SOL = 1,000,000,000 lamports). Used for tips.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Lamports(u64);

impl Lamports {
    /// Zero lamports.
    pub const ZERO: Self = Self(0);

    /// Wrap a raw lamport value.
    #[must_use]
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    /// The underlying value.
    #[must_use]
    pub const fn as_u64(self) -> u64 {
        self.0
    }

    /// Saturating addition (tips never overflow into a wrap-around bug).
    #[must_use]
    pub fn saturating_add(self, other: Self) -> Self {
        Self(self.0.saturating_add(other.0))
    }
}

impl From<u64> for Lamports {
    fn from(value: u64) -> Self {
        Self(value)
    }
}

impl fmt::Display for Lamports {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} lamports", self.0)
    }
}

/// A Solana slot number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Slot(u64);

impl Slot {
    /// Wrap a raw slot value.
    #[must_use]
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    /// The underlying value.
    #[must_use]
    pub const fn as_u64(self) -> u64 {
        self.0
    }
}

impl From<u64> for Slot {
    fn from(value: u64) -> Self {
        Self(value)
    }
}

impl fmt::Display for Slot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// A unique bundle identifier (UUID v4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BundleId(Uuid);

impl BundleId {
    /// Generate a fresh random identifier.
    #[must_use]
    pub fn generate() -> Self {
        Self(Uuid::new_v4())
    }

    /// Wrap an existing UUID (e.g. parsed from an API request).
    #[must_use]
    pub fn from_uuid(uuid: Uuid) -> Self {
        Self(uuid)
    }

    /// The underlying UUID.
    #[must_use]
    pub fn as_uuid(&self) -> Uuid {
        self.0
    }
}

impl fmt::Display for BundleId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// A raw, opaque serialized transaction payload (length-validated at construction).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawTransaction(Vec<u8>);

impl RawTransaction {
    /// Validate and wrap raw transaction bytes.
    ///
    /// # Errors
    /// Returns [`InvalidBundle::EmptyTransaction`] when empty, or
    /// [`InvalidBundle::TransactionTooLarge`] when over [`MAX_TX_BYTES`].
    pub fn new(bytes: Vec<u8>) -> Result<Self, InvalidBundle> {
        if bytes.is_empty() {
            return Err(InvalidBundle::EmptyTransaction);
        }
        if bytes.len() > MAX_TX_BYTES {
            return Err(InvalidBundle::TransactionTooLarge {
                size: bytes.len(),
                max: MAX_TX_BYTES,
            });
        }
        Ok(Self(bytes))
    }

    /// Decode and validate a base64-encoded transaction.
    ///
    /// # Errors
    /// Returns [`InvalidBundle::InvalidBase64`] on a decode failure, otherwise the
    /// same errors as [`RawTransaction::new`].
    pub fn from_base64(encoded: &str) -> Result<Self, InvalidBundle> {
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .map_err(|_| InvalidBundle::InvalidBase64)?;
        Self::new(bytes)
    }

    /// Encode the payload as standard base64.
    #[must_use]
    pub fn to_base64(&self) -> String {
        base64::engine::general_purpose::STANDARD.encode(&self.0)
    }

    /// Borrow the raw bytes.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    /// Length in bytes.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether the payload is empty (always `false` for a constructed value).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}
