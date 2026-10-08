//! krx-health-check: run the health monitor over a krx-run output dir.
//! Usage: cargo run -p krx-health --example health_check -- <out-dir>

use krx_health::HealthMonitor;
use std::collections::HashMap;

fn main() {
    let out = std::env::args().nth(1).unwrap_or_else(|| "out".to_string());
    let receipts =
        std::fs::read_to_string(format!("{out}/receipts.jsonl")).expect("receipts.jsonl");
    let mut counts: HashMap<String, usize> = HashMap::new();
    if let Ok(prov) = std::fs::read_to_string(format!("{out}/provenance.jsonl")) {
        for line in prov.lines() {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(line) {
                if let Some(rid) = v
                    .get("provenance")
                    .and_then(|p| p.get("receipt_id"))
                    .and_then(|r| r.as_str())
                {
                    *counts.entry(rid.to_string()).or_insert(0) += 1;
                }
            }
        }
    }
    let mut mon = HealthMonitor::new();
    mon.ingest_receipts(&receipts, &counts);
    println!("{}", serde_json::to_string_pretty(&mon.summary()).unwrap());
}
