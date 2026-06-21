//! Runtime configuration: a `clap` CLI with `serve` and `load` subcommands.

use clap::{Args, Parser, Subcommand};

/// BundleRelay — a Jito-style MEV bundle relay.
#[derive(Debug, Parser)]
#[command(
    name = "bundlerelay-node",
    version,
    about = "MEV bundle relay (GraphQL server + synthetic load generator)"
)]
pub struct Cli {
    /// Emit logs as JSON (recommended in production).
    #[arg(
        long,
        env = "BUNDLERELAY_LOG_JSON",
        global = true,
        default_value_t = false
    )]
    pub log_json: bool,

    /// Subcommand to run.
    #[command(subcommand)]
    pub command: Command,
}

/// Top-level subcommands.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// Serve the GraphQL API (HTTP + WebSocket subscriptions).
    Serve(ServeArgs),
    /// Submit a batch of synthetic bundles and print an acceptance report.
    Load(LoadArgs),
}

/// Arguments for the `serve` subcommand.
#[derive(Debug, Clone, Args)]
pub struct ServeArgs {
    /// Interface to bind (host name or IP).
    #[arg(long, env = "BUNDLERELAY_HOST", default_value = "127.0.0.1")]
    pub host: String,

    /// TCP port to bind.
    #[arg(long, env = "BUNDLERELAY_PORT", default_value_t = 8080)]
    pub port: u16,
}

impl Default for ServeArgs {
    fn default() -> Self {
        Self {
            host: "127.0.0.1".to_string(),
            port: 8080,
        }
    }
}

/// Arguments for the `load` subcommand.
#[derive(Debug, Clone, Args)]
pub struct LoadArgs {
    /// Number of synthetic bundles to submit.
    #[arg(long, default_value_t = 1000)]
    pub count: u64,

    /// Minimum tip in lamports (some bundles will fall below the relay floor).
    #[arg(long, default_value_t = 0)]
    pub min_tip: u64,

    /// Maximum tip in lamports.
    #[arg(long, default_value_t = 4000)]
    pub max_tip: u64,
}

impl Default for LoadArgs {
    fn default() -> Self {
        Self {
            count: 1000,
            min_tip: 0,
            max_tip: 4000,
        }
    }
}
