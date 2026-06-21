//! Mutation root — the write side: submit a bundle.

use async_graphql::{Context, Object, Result};
use chrono::Utc;

use bundlerelay_types::{Bundle, Lamports, RawTransaction};

use crate::schema::ApiContext;
use crate::types::{BundleInput, BundleReceiptObject};

/// Map any domain error into a GraphQL error without leaking internals.
fn to_err<E: std::fmt::Display>(e: E) -> async_graphql::Error {
    async_graphql::Error::new(e.to_string())
}

/// Write entry points.
pub struct MutationRoot;

#[Object]
impl MutationRoot {
    /// Submit a bundle of base64 transactions and return its receipt.
    ///
    /// Runtime rejections (tip too low, simulation failure, breaker open, rate
    /// limited, ...) are returned as a normal receipt with `state: rejected`;
    /// only structurally malformed input produces a GraphQL error.
    async fn submit_bundle(
        &self,
        ctx: &Context<'_>,
        input: BundleInput,
    ) -> Result<BundleReceiptObject> {
        let api = ctx.data_unchecked::<ApiContext>();
        let mut transactions = Vec::with_capacity(input.transactions_base64.len());
        for raw in &input.transactions_base64 {
            transactions.push(RawTransaction::from_base64(raw).map_err(to_err)?);
        }
        let bundle = Bundle::new(transactions, Lamports::new(input.tip_lamports), Utc::now())
            .map_err(to_err)?;
        let receipt = api.engine.submit(bundle).await.map_err(to_err)?;
        Ok(BundleReceiptObject::from(&receipt))
    }
}
