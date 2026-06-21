//! Broadcast-based [`EventSink`] / [`RelayEventStream`] adapter.
//!
//! Wraps a `tokio::sync::broadcast` channel so any number of GraphQL
//! subscribers can observe [`RelayEvent`]s. Lagging receivers drop the oldest
//! messages rather than blocking the producer (backpressure-by-drop).
use async_trait::async_trait;
use futures::stream::{BoxStream, StreamExt};
use tokio::sync::broadcast;
use tokio_stream::wrappers::BroadcastStream;

use bundlerelay_core::{EventSink, RelayEvent, RelayEventStream};

/// Fan-out event bus backed by a broadcast channel.
#[derive(Debug, Clone)]
pub struct BroadcastEventSink {
    tx: broadcast::Sender<RelayEvent>,
}

impl BroadcastEventSink {
    /// Create a sink with the given channel capacity (buffered events per
    /// subscriber before lag).
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        let (tx, _) = broadcast::channel(capacity.max(1));
        Self { tx }
    }

    /// Current number of live subscribers.
    #[must_use]
    pub fn receiver_count(&self) -> usize {
        self.tx.receiver_count()
    }
}

impl Default for BroadcastEventSink {
    fn default() -> Self {
        Self::new(1_024)
    }
}

#[async_trait]
impl EventSink for BroadcastEventSink {
    async fn publish(&self, event: RelayEvent) {
        // A send error only means there are no subscribers; that is not fatal.
        let _ = self.tx.send(event);
    }
}

impl RelayEventStream for BroadcastEventSink {
    fn subscribe(&self) -> BoxStream<'static, RelayEvent> {
        BroadcastStream::new(self.tx.subscribe())
            .filter_map(|res| async move { res.ok() })
            .boxed()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bundlerelay_types::{BundleId, Lamports};
    use chrono::Utc;

    fn sample_event() -> RelayEvent {
        RelayEvent::Received {
            id: BundleId::generate(),
            tip: Lamports::new(1_000),
            transaction_count: 1,
            at: Utc::now(),
        }
    }

    #[tokio::test]
    async fn subscriber_receives_published_event() {
        let sink = BroadcastEventSink::new(8);
        let mut stream = sink.subscribe();
        assert_eq!(sink.receiver_count(), 1);

        let event = sample_event();
        sink.publish(event.clone()).await;

        let got = stream.next().await.unwrap();
        assert_eq!(got.kind(), "received");
    }

    #[tokio::test]
    async fn publish_without_subscribers_is_ok() {
        let sink = BroadcastEventSink::new(8);
        assert_eq!(sink.receiver_count(), 0);
        sink.publish(sample_event()).await; // must not panic
    }
}
