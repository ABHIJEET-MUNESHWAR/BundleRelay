//! In-memory [`BundleRepository`] backed by a `parking_lot` mutex.
//!
//! Suitable for tests, demos, and single-node operation. One row is stored per
//! bundle; [`BundleRepository::update`] replaces the row in place so the latest
//! status is always reflected.
use async_trait::async_trait;
use parking_lot::Mutex;

use bundlerelay_core::{BundleRepository, PortError};
use bundlerelay_types::{BundleId, BundleReceipt, BundleStatus, RelayStats};

/// Thread-safe, in-memory bundle store.
#[derive(Debug, Default)]
pub struct MemoryBundleRepository {
    rows: Mutex<Vec<BundleReceipt>>,
}

impl MemoryBundleRepository {
    /// Create an empty repository.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of stored bundles.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rows.lock().len()
    }

    /// Whether the repository holds no bundles.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.lock().is_empty()
    }
}

#[async_trait]
impl BundleRepository for MemoryBundleRepository {
    async fn save(&self, receipt: BundleReceipt) -> Result<(), PortError> {
        self.rows.lock().push(receipt);
        Ok(())
    }

    async fn update(&self, receipt: BundleReceipt) -> Result<(), PortError> {
        let mut rows = self.rows.lock();
        if let Some(slot) = rows.iter_mut().find(|r| r.id == receipt.id) {
            *slot = receipt;
        } else {
            rows.push(receipt);
        }
        Ok(())
    }

    async fn get(&self, id: BundleId) -> Result<Option<BundleReceipt>, PortError> {
        Ok(self.rows.lock().iter().find(|r| r.id == id).cloned())
    }

    async fn list_recent(&self, limit: usize) -> Result<Vec<BundleReceipt>, PortError> {
        let mut rows = self.rows.lock().clone();
        rows.sort_by(|a, b| b.received_at.cmp(&a.received_at));
        rows.truncate(limit);
        Ok(rows)
    }

    async fn top_by_tip(&self, limit: usize) -> Result<Vec<BundleReceipt>, PortError> {
        let mut rows = self.rows.lock().clone();
        rows.sort_by(|a, b| b.tip.cmp(&a.tip));
        rows.truncate(limit);
        Ok(rows)
    }

    async fn stats(&self) -> Result<RelayStats, PortError> {
        let rows = self.rows.lock();
        let mut stats = RelayStats {
            received: rows.len() as u64,
            ..RelayStats::default()
        };
        for r in rows.iter() {
            if r.compute_units.is_some() {
                stats.simulated += 1;
            }
            match r.status {
                BundleStatus::Forwarded { .. } => stats.forwarded += 1,
                BundleStatus::Landed { .. } => {
                    stats.forwarded += 1;
                    stats.landed += 1;
                }
                BundleStatus::Rejected { .. } => stats.rejected += 1,
                _ => {}
            }
        }
        Ok(stats)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    use bundlerelay_types::{Bundle, Lamports, RawTransaction, RejectReason};

    fn receipt(tip: u64) -> BundleReceipt {
        let tx = RawTransaction::new(vec![1u8; 32]).unwrap();
        let bundle = Bundle::new(vec![tx], Lamports::new(tip), Utc::now()).unwrap();
        BundleReceipt::received(&bundle, Utc::now())
    }

    #[tokio::test]
    async fn save_get_round_trip() {
        let repo = MemoryBundleRepository::new();
        assert!(repo.is_empty());
        let r = receipt(1_000);
        let id = r.id;
        repo.save(r).await.unwrap();
        assert_eq!(repo.len(), 1);
        let fetched = repo.get(id).await.unwrap().unwrap();
        assert_eq!(fetched.id, id);
        assert!(repo.get(BundleId::generate()).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn update_replaces_in_place() {
        let repo = MemoryBundleRepository::new();
        let mut r = receipt(1_000);
        let id = r.id;
        repo.save(r.clone()).await.unwrap();
        r.status = BundleStatus::Forwarded { slot: 9 };
        r.target_slot = Some(9);
        repo.update(r).await.unwrap();
        assert_eq!(repo.len(), 1);
        let fetched = repo.get(id).await.unwrap().unwrap();
        assert_eq!(fetched.status, BundleStatus::Forwarded { slot: 9 });
    }

    #[tokio::test]
    async fn recent_and_top_by_tip_order() {
        let repo = MemoryBundleRepository::new();
        repo.save(receipt(100)).await.unwrap();
        repo.save(receipt(900)).await.unwrap();
        repo.save(receipt(500)).await.unwrap();
        let top = repo.top_by_tip(2).await.unwrap();
        assert_eq!(top.len(), 2);
        assert_eq!(top[0].tip, Lamports::new(900));
        assert_eq!(top[1].tip, Lamports::new(500));
        let recent = repo.list_recent(10).await.unwrap();
        assert_eq!(recent.len(), 3);
    }

    #[tokio::test]
    async fn stats_counts_statuses() {
        let repo = MemoryBundleRepository::new();
        let mut forwarded = receipt(1_000);
        forwarded.status = BundleStatus::Forwarded { slot: 1 };
        forwarded.compute_units = Some(5_000);
        repo.save(forwarded).await.unwrap();

        let mut rejected = receipt(10);
        rejected.status = BundleStatus::Rejected {
            reason: RejectReason::TipTooLow,
        };
        repo.save(rejected).await.unwrap();

        let stats = repo.stats().await.unwrap();
        assert_eq!(stats.received, 2);
        assert_eq!(stats.forwarded, 1);
        assert_eq!(stats.rejected, 1);
        assert_eq!(stats.simulated, 1);
    }
}
