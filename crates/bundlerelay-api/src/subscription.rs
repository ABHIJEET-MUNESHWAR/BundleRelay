//! Subscription root — the live read side over the relay event stream.

use async_graphql::{Context, Subscription};
use futures::{Stream, StreamExt};

use crate::schema::ApiContext;
use crate::types::RelayEventObject;

/// Streaming entry points.
pub struct SubscriptionRoot;

#[Subscription]
impl SubscriptionRoot {
    /// Live stream of bundle lifecycle events
    /// (received → simulated → forwarded / rejected).
    ///
    /// Each subscriber gets an independent broadcast receiver; a slow consumer
    /// only drops its own backlog and never stalls the engine.
    async fn bundle_events(
        &self,
        ctx: &Context<'_>,
    ) -> impl Stream<Item = RelayEventObject> + 'static {
        ctx.data_unchecked::<ApiContext>()
            .events
            .subscribe()
            .map(RelayEventObject::from)
    }
}
