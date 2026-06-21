//! `bundlerelay-node` — composition root + CLI (`serve` / `load`).
//!
//! Wires the `bundlerelay-infra` adapters into the `bundlerelay-core` engine,
//! exposes the `bundlerelay-api` GraphQL schema over axum (HTTP + WebSocket),
//! and provides a synthetic load generator. This is the only crate that depends
//! on every layer.
#![forbid(unsafe_code)]

pub mod config;
pub mod load;
pub mod startup;
pub mod telemetry;

pub use config::{Cli, Command, LoadArgs, ServeArgs};

/// Dispatch a parsed CLI to the matching subcommand.
pub async fn run(cli: Cli) -> anyhow::Result<()> {
    match cli.command {
        Command::Serve(args) => startup::run_server(args).await,
        Command::Load(args) => load::run_load(args).await,
    }
}
