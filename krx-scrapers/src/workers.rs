//! krx workers: multithreaded fetch pool with RAM-grounded sizing.
//!
//! Hardware discipline (from his spec): "How many workers could i scale up
//! to on my ram i have available". Worker count is DERIVED from available
//! RAM, never chosen by vibes:
//!
//!   workers = clamp(MemAvailable_MB / MB_PER_WORKER, 1, MAX_WORKERS)
//!
//! MB_PER_WORKER = 256: a blocking fetch thread holds an 8MB stack, a
//! reqwest connection, and up to MAX_BODY_BYTES (2MB) of body in RAM.
//! 256MB per worker keeps the pool safely under MemAvailable even when
//! every worker is mid-fetch on a full-size body — his "shit laptop
//! crashing" constraint, encoded as a constant.
//!
//! Politeness is SHARED, not per-worker: all workers fetch through one
//! client whose throttle state is Arc-guarded, so per-host ban-math rates
//! and 429/503 backoff stay coordinated across threads. Default throttle is
//! AGGRESSIVE (ban math measures the rate); override with
//! KRAMPUS_THROTTLE=standard|polite or the --throttle flag.
//! Results return in deterministic worker-index order; dedup and JSONL
//! appends stay serial in the caller.

use krx_core::client::FetchResult;
use krx_core::source::SourceSpec;

/// MB of available RAM budgeted per worker thread.
pub const MB_PER_WORKER: u64 = 256;
/// Hard ceiling on the pool: beyond this, thread overhead and per-host
/// politeness gates dominate anyway.
pub const MAX_WORKERS: usize = 32;

/// Available RAM in MB, from /proc/meminfo. None on non-Linux or parse failure.
pub fn mem_available_mb() -> Option<u64> {
    let text = std::fs::read_to_string("/proc/meminfo").ok()?;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("MemAvailable:") {
            let kb: u64 = rest.split_whitespace().next()?.parse().ok()?;
            return Some(kb / 1024);
        }
    }
    None
}

/// Pure sizing math: mem_mb -> worker count. Tested below.
pub fn worker_count_for_mb(mem_mb: u64) -> usize {
    let w = (mem_mb / MB_PER_WORKER) as usize;
    w.clamp(1, MAX_WORKERS)
}

/// RAM-grounded worker count for this machine. Returns (workers, mem_mb).
/// mem_mb is None when RAM could not be read (non-Linux); workers then
/// fall back to 4, the honest conservative default for an unknown box.
pub fn ram_grounded_worker_count() -> (usize, Option<u64>) {
    match mem_available_mb() {
        Some(mb) => (worker_count_for_mb(mb), Some(mb)),
        None => (4, None),
    }
}

/// Round-robin shard: spreads same-host specs across workers so per-host
/// politeness gates don't serialize a single worker.
pub fn shard_specs(specs: Vec<SourceSpec>, n: usize) -> Vec<Vec<SourceSpec>> {
    let n = n.max(1);
    let mut shards: Vec<Vec<SourceSpec>> = (0..n).map(|_| Vec::new()).collect();
    for (i, spec) in specs.into_iter().enumerate() {
        shards[i % n].push(spec);
    }
    shards
}

/// Fetch every spec across `n_workers` threads. `fetch` is shared behind
/// Arc; results come back as (spec, result) pairs in deterministic
/// worker-index order.
pub fn run_parallel<F>(
    specs: Vec<SourceSpec>,
    n_workers: usize,
    fetch: F,
) -> Vec<(SourceSpec, FetchResult)>
where
    F: Fn(&SourceSpec) -> FetchResult + Send + Sync + 'static,
{
    let shards = shard_specs(specs, n_workers);
    let fetch = std::sync::Arc::new(fetch);
    let (tx, rx) = std::sync::mpsc::channel::<(usize, Vec<(SourceSpec, FetchResult)>)>();
    for (i, shard) in shards.into_iter().enumerate() {
        let tx = tx.clone();
        let fetch = std::sync::Arc::clone(&fetch);
        std::thread::spawn(move || {
            let results: Vec<(SourceSpec, FetchResult)> = shard
                .into_iter()
                .map(|spec| {
                    let res = fetch(&spec);
                    (spec, res)
                })
                .collect();
            let _ = tx.send((i, results));
        });
    }
    drop(tx);
    let mut out: Vec<(usize, Vec<(SourceSpec, FetchResult)>)> = rx.iter().collect();
    out.sort_by_key(|(i, _)| *i);
    out.into_iter().flat_map(|(_, pairs)| pairs).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use krx_core::source::ParserKind;

    fn stub_spec(id: &str) -> SourceSpec {
        SourceSpec::new(id, "test", id, "https://example.com/", ParserKind::Text)
    }

    #[test]
    fn sizing_math_boundaries() {
        assert_eq!(worker_count_for_mb(0), 1);
        assert_eq!(worker_count_for_mb(1), 1);
        assert_eq!(worker_count_for_mb(255), 1);
        assert_eq!(worker_count_for_mb(256), 1);
        assert_eq!(worker_count_for_mb(512), 2);
        assert_eq!(worker_count_for_mb(1024), 4);
        assert_eq!(worker_count_for_mb(8192), 32);
        assert_eq!(worker_count_for_mb(1_000_000), MAX_WORKERS); // capped
    }

    #[test]
    fn shards_round_robin() {
        let specs: Vec<SourceSpec> = (0..5).map(|i| stub_spec(&format!("s{i}"))).collect();
        let shards = shard_specs(specs, 2);
        assert_eq!(shards.len(), 2);
        let ids0: Vec<&str> = shards[0].iter().map(|s| s.id.as_str()).collect();
        let ids1: Vec<&str> = shards[1].iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids0, vec!["s0", "s2", "s4"]);
        assert_eq!(ids1, vec!["s1", "s3"]);
    }

    #[test]
    fn shards_zero_workers_clamps_to_one() {
        let specs: Vec<SourceSpec> = (0..3).map(|i| stub_spec(&format!("s{i}"))).collect();
        let shards = shard_specs(specs, 0);
        assert_eq!(shards.len(), 1);
        assert_eq!(shards[0].len(), 3);
    }

    #[test]
    fn parallel_stub_fetch_collects_everything() {
        use krx_core::receipt::Receipt;
        let specs: Vec<SourceSpec> = (0..10).map(|i| stub_spec(&format!("s{i}"))).collect();
        let out = run_parallel(specs, 3, |s: &SourceSpec| {
            let receipt = Receipt::new(
                &s.id,
                &s.category,
                &s.url,
                chrono::Utc::now(),
                Some(200),
                b"ok",
                1,
                None,
                "test",
                true,
                "stub",
            );
            FetchResult {
                receipt,
                items: Vec::new(),
                etag: None,
                last_modified: None,
            }
        });
        assert_eq!(out.len(), 10);
        let ids: Vec<&str> = out.iter().map(|(s, _)| s.id.as_str()).collect();
        // deterministic worker-index order: worker0 gets s0,s3,s6,s9 / worker1 s1,s4,s7 / worker2 s2,s5,s8
        assert_eq!(
            ids,
            vec!["s0", "s3", "s6", "s9", "s1", "s4", "s7", "s2", "s5", "s8"]
        );
        // every receipt matches its spec
        for (s, r) in &out {
            assert_eq!(r.receipt.scraper_id, s.id);
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn mem_available_reads_on_linux() {
        let mb = mem_available_mb();
        assert!(mb.is_some(), "/proc/meminfo should be readable on linux");
        assert!(mb.unwrap() > 0);
    }
}
