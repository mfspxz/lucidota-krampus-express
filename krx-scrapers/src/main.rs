//! krx-run: run the scraper fleet.
//!
//! Usage: krx-run [--batch <category>] [--out <dir>]
//!
//! Fetches every enabled scraper through the polite client, writes:
//! - receipts.jsonl   (one receipt per fetch)
//! - items.jsonl      (deduped items)
//! - provenance.jsonl (item -> receipt linkage)
//! and prints a dashboard summary to stdout.

use krx_core::KrampusClient;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;

fn append_jsonl(path: &PathBuf, v: &serde_json::Value) {
    let mut f = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .expect("open jsonl");
    writeln!(f, "{}", serde_json::to_string(v).expect("json")).expect("write");
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut batch: Option<String> = None;
    let mut out = PathBuf::from("out");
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
            _ => i += 1,
        }
    }
    std::fs::create_dir_all(&out).expect("out dir");

    let specs: Vec<krx_core::SourceSpec> = match &batch {
        Some(b) => krx_scrapers::batch(b),
        None => krx_scrapers::all_sources(),
    };
    println!("krx-run: {} scrapers{}", specs.len(), batch.as_ref().map(|b| format!(" (batch {b})")).unwrap_or_default());

    let client = KrampusClient::new().expect("client");
    let mut dedup = krx_dedup::DedupStore::load(&out.join("seen.jsonl"));
    let mut ok = 0usize;
    let mut failed = 0usize;
    let mut items_new = 0usize;

    for spec in &specs {
        if !spec.enabled {
            continue;
        }
        let res = client.fetch(spec);
        let r = &res.receipt;
        let success = r.error.is_none() && r.status_code.map(|s| (200..300).contains(&s)).unwrap_or(false);
        if success {
            ok += 1;
        } else {
            failed += 1;
        }
        append_jsonl(&out.join("receipts.jsonl"), &serde_json::to_value(r).unwrap());
        for item in &res.items {
            if dedup.check_new(item) {
                items_new += 1;
                let prov = krx_provenance::Provenance::from_fetch(item, r, None, None);
                append_jsonl(&out.join("items.jsonl"), &serde_json::to_value(item).unwrap());
                append_jsonl(
                    &out.join("provenance.jsonl"),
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

    println!("----\nscrapers={} ok={} failed={} new_items={}", specs.len(), ok, failed, items_new);
}
