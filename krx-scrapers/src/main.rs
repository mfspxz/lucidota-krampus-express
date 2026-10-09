//! krx-run: run the scraper fleet.
//!
//! Usage: krx-run [--batch <category>] [--out <dir>] [--workers <n>]
//!                [--throttle aggressive|standard|polite] [--sneak]
//!
//! Throttle defaults to AGGRESSIVE (his order 2026-10-08): ban math measures
//! the per-host rate, sneak-thru sessions rotate UA + retry challenges.
//! Fetches every enabled scraper through the client (parallel worker pool,
//! RAM-grounded sizing), writes:
//! - receipts.jsonl   (one receipt per fetch)
//! - items.jsonl      (deduped items)
//! - provenance.jsonl (item -> receipt linkage)
//! and prints a dashboard summary to stdout.

use krx_core::KrampusClient;
use std::fs::OpenOptions;
use std::io::{BufWriter, Write};
use std::path::PathBuf;
use std::sync::Arc;

/// Buffered JSONL writer: held open for the whole run. The old per-line
/// open/append/close did 3 syscalls per receipt and per item — with 144
/// scrapers and thousands of items that dominated wall-clock on slow disks.
struct JsonlWriter {
    inner: BufWriter<std::fs::File>,
}

impl JsonlWriter {
    fn open(path: &PathBuf) -> Self {
        let f = OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .expect("open jsonl");
        JsonlWriter {
            inner: BufWriter::with_capacity(64 * 1024, f),
        }
    }

    fn write(&mut self, v: &serde_json::Value) {
        let s = serde_json::to_string(v).expect("json");
        self.inner.write_all(s.as_bytes()).expect("write");
        self.inner.write_all(b"\n").expect("write");
    }

    fn flush(&mut self) {
        self.inner.flush().expect("flush");
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut batch: Option<String> = None;
    let mut out = PathBuf::from("out");
    let mut workers_arg: Option<usize> = None;
    let mut throttle_arg: Option<String> = None;
    let mut sneak = false;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--batch" => {
                batch = Some(args[i + 1].clone());
                i += 2;
            }
            "--out" => {
                out = PathBuf::from(&args[i + 1]);
                i += 2;
            }
            "--workers" => {
                workers_arg = Some(args[i + 1].parse().expect("--workers <n>"));
                i += 2;
            }
            "--throttle" => {
                throttle_arg = Some(args[i + 1].clone());
                i += 2;
            }
            "--sneak" => {
                sneak = true;
                i += 1;
            }
            _ => i += 1,
        }
    }
    std::fs::create_dir_all(&out).expect("out dir");

    let specs: Vec<krx_core::SourceSpec> = match &batch {
        Some(b) => krx_scrapers::batch(b),
        None => krx_scrapers::all_sources(),
    };
    let enabled: Vec<krx_core::SourceSpec> =
        specs.into_iter().filter(|s| s.enabled).collect();
    println!("krx-run: {} scrapers{}", enabled.len(), batch.as_ref().map(|b| format!(" (batch {b})")).unwrap_or_default());

    let (n_workers, mem_mb) = match workers_arg {
        Some(n) => (n.max(1), None),
        None => krx_scrapers::workers::ram_grounded_worker_count(),
    };
    match mem_mb {
        Some(mb) => println!(
            "workers={n_workers} (MemAvailable {mb} MB / {} MB per worker)",
            krx_scrapers::workers::MB_PER_WORKER
        ),
        None => println!("workers={n_workers} (RAM unreadable, explicit or fallback)"),
    }

    if let Some(t) = throttle_arg {
        std::env::set_var("KRAMPUS_THROTTLE", t);
    }
    let mut client = KrampusClient::new().expect("client");
    if sneak {
        client = client.sneak();
        println!("sneak-thru: ON (rotating UA + cookie jar + challenge retry)");
    }
    println!("throttle: {:?}", client.throttle().config.mode);
    let client = Arc::new(client);
    let results = krx_scrapers::workers::run_parallel(enabled, n_workers, move |spec| {
        client.fetch(spec)
    });

    let mut dedup = krx_dedup::DedupStore::load(&out.join("seen.jsonl"));
    let mut ok = 0usize;
    let mut failed = 0usize;
    let mut items_new = 0usize;

    let mut receipts_w = JsonlWriter::open(&out.join("receipts.jsonl"));
    let mut items_w = JsonlWriter::open(&out.join("items.jsonl"));
    let mut prov_w = JsonlWriter::open(&out.join("provenance.jsonl"));

    // Hash chain: each receipt links to the previous receipt's id.
    // Deletion/reordering of receipts.jsonl is detectable via verify_chain. (RT-A2-001)
    let mut prev_receipt_id: Option<String> = None;

    for (spec, res) in &results {
        let mut r = res.receipt.clone();
        if let Some(prev) = &prev_receipt_id {
            r = r.with_prev(prev);
        }
        prev_receipt_id = Some(r.receipt_id.clone());
        let success = r.error.is_none() && r.status_code.map(|s| (200..300).contains(&s)).unwrap_or(false);
        if success {
            ok += 1;
        } else {
            failed += 1;
        }
        receipts_w.write(&serde_json::to_value(&r).unwrap());
        for item in &res.items {
            if dedup.check_new(item) {
                items_new += 1;
                let prov = krx_provenance::Provenance::from_fetch(
                    item,
                    &r,
                    res.etag.clone(),
                    res.last_modified.clone(),
                );
                items_w.write(&serde_json::to_value(item).unwrap());
                prov_w.write(
                    &serde_json::to_value(&krx_provenance::ProvenancedItem {
                        item: item.clone(),
                        provenance: prov,
                    })
                    .unwrap(),
                );
            }
        }
        println!(
            "{} {:>3} items  {} {}",
            if success { "OK  " } else { "FAIL" },
            res.items.len(),
            spec.id,
            r.error.as_deref().unwrap_or("")
        );
    }
    receipts_w.flush();
    items_w.flush();
    prov_w.flush();

    println!("----\nscrapers={} ok={} failed={} new_items={} workers={}", results.len(), ok, failed, items_new, n_workers);
}
