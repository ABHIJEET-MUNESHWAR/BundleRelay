//! CLI load generator: submit synthetic bundles and print an acceptance report.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use chrono::Utc;

use bundlerelay_types::{Bundle, BundleStatus, Lamports, RawTransaction};

use crate::config::LoadArgs;
use crate::startup::build_engine;

/// Run a synthetic load described by `args` and print an acceptance report.
///
/// Tips are spread across `[min_tip, max_tip)`; bundles below the relay's tip
/// floor are rejected, so the report exercises both the happy and reject paths.
pub async fn run_load(args: LoadArgs) -> anyhow::Result<()> {
    let (engine, _events) = build_engine();
    println!(
        "BundleRelay load — submitting {} bundles (tip {}..={} lamports)\n",
        args.count, args.min_tip, args.max_tip
    );

    let span = args.max_tip.saturating_sub(args.min_tip).max(1);
    let mut report = LoadReport::default();
    let started = Instant::now();

    for i in 0..args.count {
        let tip = args.min_tip + i.wrapping_mul(2_654_435_761) % span;
        let tx_count = 1 + (i % 3) as usize;
        let mut transactions = Vec::with_capacity(tx_count);
        for j in 0..tx_count {
            let size = 64 + ((i + j as u64) % 128) as usize;
            transactions.push(RawTransaction::new(vec![(i % 251) as u8; size])?);
        }
        let bundle = Bundle::new(transactions, Lamports::new(tip), Utc::now())?;
        let receipt = engine.submit(bundle).await?;
        report.record(&receipt.status);
    }

    report.print(started.elapsed(), args.count);
    Ok(())
}

/// Tally of bundle outcomes for the load report.
#[derive(Default)]
struct LoadReport {
    forwarded: u64,
    rejected: u64,
    other: u64,
    reject_breakdown: BTreeMap<&'static str, u64>,
}

impl LoadReport {
    fn record(&mut self, status: &BundleStatus) {
        match status {
            BundleStatus::Forwarded { .. } | BundleStatus::Landed { .. } => self.forwarded += 1,
            BundleStatus::Rejected { reason } => {
                self.rejected += 1;
                *self.reject_breakdown.entry(reason.code()).or_default() += 1;
            }
            _ => self.other += 1,
        }
    }

    fn print(&self, elapsed: Duration, count: u64) {
        let secs = elapsed.as_secs_f64().max(f64::EPSILON);
        println!("results:");
        println!("  submitted : {count}");
        println!(
            "  forwarded : {:>6} ({:>5.1}%)",
            self.forwarded,
            pct(self.forwarded, count)
        );
        println!(
            "  rejected  : {:>6} ({:>5.1}%)",
            self.rejected,
            pct(self.rejected, count)
        );
        for (reason, n) in &self.reject_breakdown {
            println!("      {reason:<26} {n}");
        }
        if self.other > 0 {
            println!("  other     : {:>6}", self.other);
        }
        println!("  elapsed   : {:>8.3} ms", elapsed.as_secs_f64() * 1_000.0);
        println!("  throughput: {:>8.0} bundles/s", count as f64 / secs);
    }
}

fn pct(n: u64, total: u64) -> f64 {
    if total == 0 {
        0.0
    } else {
        n as f64 * 100.0 / total as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn small_load_runs() {
        let args = LoadArgs {
            count: 50,
            min_tip: 0,
            max_tip: 4000,
        };
        run_load(args).await.unwrap();
    }

    #[test]
    fn report_records_outcomes() {
        let mut report = LoadReport::default();
        report.record(&BundleStatus::Forwarded { slot: 1 });
        report.record(&BundleStatus::Rejected {
            reason: bundlerelay_types::RejectReason::TipTooLow,
        });
        assert_eq!(report.forwarded, 1);
        assert_eq!(report.rejected, 1);
        assert_eq!(report.reject_breakdown.get("tip_too_low"), Some(&1));
    }
}
