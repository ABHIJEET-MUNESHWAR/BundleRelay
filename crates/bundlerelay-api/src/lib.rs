//! `bundlerelay-api` — the GraphQL surface (guideline #7: GraphQL over REST).
//!
//! Defines the schema (queries, a submit mutation, and a live subscription)
//! plus the [`ApiContext`] the composition root injects. Transport (axum +
//! WebSocket) lives in `bundlerelay-node`; this crate is transport-agnostic so
//! the schema can be unit-tested in-process against the simulated infra
//! adapters.
#![forbid(unsafe_code)]

pub mod mutation;
pub mod query;
pub mod schema;
pub mod subscription;
pub mod types;

pub use mutation::MutationRoot;
pub use query::QueryRoot;
pub use schema::{build_schema, ApiContext, BundleRelaySchema};
pub use subscription::SubscriptionRoot;
pub use types::{BundleInput, BundleReceiptObject, RelayEventObject, RelayStatsObject};

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use base64::engine::general_purpose::STANDARD;
    use base64::Engine as _;

    use bundlerelay_core::{RelayConfig, RelayDeps, RelayEngine, RelayEventStream};
    use bundlerelay_infra::{
        BroadcastEventSink, MemoryBundleRepository, SimBlockEngine, SimBundleSimulator, SystemClock,
    };

    use super::*;

    fn test_schema() -> BundleRelaySchema {
        let events = Arc::new(BroadcastEventSink::default());
        let deps = Arc::new(RelayDeps {
            simulator: Arc::new(SimBundleSimulator::new()),
            block_engine: Arc::new(SimBlockEngine::new(100)),
            repo: Arc::new(MemoryBundleRepository::new()),
            events: events.clone(),
            clock: Arc::new(SystemClock),
        });
        let engine = RelayEngine::new(deps, RelayConfig::default());
        let events: Arc<dyn RelayEventStream> = events;
        build_schema(ApiContext::new(engine, events))
    }

    fn b64(bytes: &[u8]) -> String {
        STANDARD.encode(bytes)
    }

    #[tokio::test]
    async fn api_version_query_works() {
        let schema = test_schema();
        let res = schema.execute("{ apiVersion }").await;
        assert!(res.errors.is_empty(), "{:?}", res.errors);
    }

    #[tokio::test]
    async fn submit_bundle_forwards_and_lists() {
        let schema = test_schema();
        let tx = b64(&[7u8; 64]);
        let mutation = format!(
            r#"
            mutation {{
                submitBundle(input: {{ transactionsBase64: ["{tx}"], tipLamports: 50000 }}) {{
                    state
                    tipLamports
                    transactionCount
                    targetSlot
                }}
            }}
        "#
        );
        let res = schema.execute(&mutation).await;
        assert!(res.errors.is_empty(), "{:?}", res.errors);
        let data = res.data.into_json().unwrap();
        assert_eq!(data["submitBundle"]["state"], "forwarded");
        assert_eq!(data["submitBundle"]["tipLamports"], 50000);
        assert_eq!(data["submitBundle"]["transactionCount"], 1);

        let res = schema
            .execute("{ recentBundles { state } relayStats { received forwarded } breakerState }")
            .await;
        assert!(res.errors.is_empty(), "{:?}", res.errors);
        let data = res.data.into_json().unwrap();
        assert_eq!(data["recentBundles"][0]["state"], "forwarded");
        assert_eq!(data["relayStats"]["forwarded"], 1);
        assert_eq!(data["breakerState"], "closed");
    }

    #[tokio::test]
    async fn low_tip_bundle_is_rejected() {
        let schema = test_schema();
        let tx = b64(&[7u8; 64]);
        let mutation = format!(
            r#"
            mutation {{
                submitBundle(input: {{ transactionsBase64: ["{tx}"], tipLamports: 1 }}) {{
                    state
                    rejectReason
                }}
            }}
        "#
        );
        let res = schema.execute(&mutation).await;
        assert!(res.errors.is_empty(), "{:?}", res.errors);
        let data = res.data.into_json().unwrap();
        assert_eq!(data["submitBundle"]["state"], "rejected");
        assert_eq!(data["submitBundle"]["rejectReason"], "tip_too_low");
    }

    #[tokio::test]
    async fn invalid_base64_is_rejected() {
        let schema = test_schema();
        let mutation = r#"
            mutation {
                submitBundle(input: { transactionsBase64: ["!!!not-valid!!!"], tipLamports: 50000 }) {
                    state
                }
            }
        "#;
        let res = schema.execute(mutation).await;
        assert!(!res.errors.is_empty(), "invalid base64 must error");
    }
}
