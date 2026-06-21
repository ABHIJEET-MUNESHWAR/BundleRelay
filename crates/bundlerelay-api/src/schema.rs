//! Schema assembly: the shared context and the depth/complexity-limited schema.

use std::sync::Arc;

use async_graphql::Schema;

use bundlerelay_core::{RelayEngine, RelayEventStream};

use crate::mutation::MutationRoot;
use crate::query::QueryRoot;
use crate::subscription::SubscriptionRoot;

/// Shared state injected into every resolver via [`async_graphql::Context`].
#[derive(Clone)]
pub struct ApiContext {
    /// The relay engine (write side + read model).
    pub engine: RelayEngine,
    /// Subscribable event source for the `bundleEvents` subscription.
    pub events: Arc<dyn RelayEventStream>,
}

impl ApiContext {
    /// Assemble a context from the engine and event stream.
    #[must_use]
    pub fn new(engine: RelayEngine, events: Arc<dyn RelayEventStream>) -> Self {
        Self { engine, events }
    }
}

/// The fully-typed schema for this service.
pub type BundleRelaySchema = Schema<QueryRoot, MutationRoot, SubscriptionRoot>;

/// Build the schema with the given context.
///
/// Depth and complexity limits cap the cost of any single query — a cheap,
/// always-on guard against pathological/abusive documents (DoS resilience).
#[must_use]
pub fn build_schema(context: ApiContext) -> BundleRelaySchema {
    Schema::build(QueryRoot, MutationRoot, SubscriptionRoot)
        .data(context)
        .limit_depth(12)
        .limit_complexity(256)
        .finish()
}
