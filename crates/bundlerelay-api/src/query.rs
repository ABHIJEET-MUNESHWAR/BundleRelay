//! Query root — the read side (CQRS).

use async_graphql::{Context, Object, Result};

use bundlerelay_types::BundleId;

use crate::schema::ApiContext;
use crate::types::{BundleReceiptObject, RelayStatsObject};

/// Map any domain error into a GraphQL error without leaking internals.
fn to_err<E: std::fmt::Display>(e: E) -> async_graphql::Error {
    async_graphql::Error::new(e.to_string())
}

/// Read-only entry points.
pub struct QueryRoot;

#[Object]
impl QueryRoot {
    /// The running API version (also serves as a liveness probe).
    async fn api_version(&self) -> &str {
        env!("CARGO_PKG_VERSION")
    }

    /// The current circuit-breaker state (`closed` / `open` / `half_open`).
    async fn breaker_state(&self, ctx: &Context<'_>) -> &str {
        ctx.data_unchecked::<ApiContext>().engine.breaker_state()
    }

    /// A single bundle receipt by its id.
    async fn bundle(&self, ctx: &Context<'_>, id: String) -> Result<Option<BundleReceiptObject>> {
        let api = ctx.data_unchecked::<ApiContext>();
        let uuid = uuid::Uuid::parse_str(&id).map_err(to_err)?;
        let receipt = api
            .engine
            .get(BundleId::from_uuid(uuid))
            .await
            .map_err(to_err)?;
        Ok(receipt.as_ref().map(BundleReceiptObject::from))
    }

    /// The most recently received bundles, newest first (bounded).
    async fn recent_bundles(
        &self,
        ctx: &Context<'_>,
        #[graphql(default = 20)] limit: i32,
    ) -> Result<Vec<BundleReceiptObject>> {
        let api = ctx.data_unchecked::<ApiContext>();
        let limit = limit.clamp(1, 200) as usize;
        let rows = api.engine.recent(limit).await.map_err(to_err)?;
        Ok(rows.iter().map(BundleReceiptObject::from).collect())
    }

    /// Bundles ordered by descending tip — the auction view (bounded).
    async fn top_bundles_by_tip(
        &self,
        ctx: &Context<'_>,
        #[graphql(default = 20)] limit: i32,
    ) -> Result<Vec<BundleReceiptObject>> {
        let api = ctx.data_unchecked::<ApiContext>();
        let limit = limit.clamp(1, 200) as usize;
        let rows = api.engine.top_by_tip(limit).await.map_err(to_err)?;
        Ok(rows.iter().map(BundleReceiptObject::from).collect())
    }

    /// Aggregate relay statistics.
    async fn relay_stats(&self, ctx: &Context<'_>) -> Result<RelayStatsObject> {
        let api = ctx.data_unchecked::<ApiContext>();
        let stats = api.engine.stats().await.map_err(to_err)?;
        Ok(RelayStatsObject::from(stats))
    }
}
