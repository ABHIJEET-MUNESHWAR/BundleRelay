//! Binary entry point for `bundlerelay-node`.

use clap::Parser;

use bundlerelay_node::config::Cli;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // Load `.env` if present (ignored when absent).
    let _ = dotenvy::dotenv();

    let cli = Cli::parse();
    bundlerelay_node::telemetry::init_tracing(cli.log_json);
    bundlerelay_node::run(cli).await
}
