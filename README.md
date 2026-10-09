# Krampus Express — polite scraper fleet

Rust-first scraper framework + 144-scraper fleet. Built 2026-10-06 (krx-001..022 slice of master-scaffold).

## Crates

| Crate | Item | What |
|---|---|---|
| krx-core | krx-001 | Framework: `KrampusClient`, `Receipt` (blake2b-256, tamper-evident), `SourceSpec`, pure parsers (feed/json/html/text), `Politeness` (robots.txt RFC9309, per-host ≥2s, crawl-delay, 429/503 backoff) |
| krx-provenance | krx-002 | `Provenance` (item→receipt→content hash), named normalization pipeline v1, `verify_identity()` |
| krx-scheduler | krx-003 | Fixed-interval polite scheduler, deterministic due order, per-scraper exponential backoff, JSON state |
| krx-dedup | krx-004 | Content-addressed dedup (cross-scraper collapse), crash-safe JSONL seen-set |
| krx-scrapers | krx-005..016 | 144 scrapers as embedded data (`data/sources.json`), 12 batches × 12; `krx-run` binary |
| krx-health | krx-18 | Health monitor: ingests receipts, auto-disables at 5 consecutive failures, tampered receipts rejected, operator re-enable only |
| krx-hardening | krx-19 | Honest-only hardening: identified UA variants, no browser spoofing, `audit_request()` rejects impersonation/bypass |
| krx-exchange | krx-20 | `res_scraper` Exchange resource doc + `tools/register_exchange.py` |
| krx-redteam | krx-21 | 11-case adversarial battery (entity bombs, deep nesting, sibling bombs, binary bodies) — all clean |
| krx-organelles | krx-22 | `kx` (extract) + `kn` (normalize) native organelles on the organelles-domain host |

## Politeness (non-negotiable)

- robots.txt fetched per host, cached 24h. **Disallow is never overridden** — no bypass flag exists.
- ≥2s between requests per host (crawl-delay wins if larger).
- 429/503 → exponential backoff per host (cap 10 min).
- Honest UA: `KrampusExpress/0.1 (+https://cutecity.cc)` (+ per-host identified variants).
- 25s timeout, 2MB body cap. $0: cargo + free feeds/APIs only, no keyed services.

## Running the fleet

```bash
cargo build --release
./target/release/krx-run --out out            # all 144
./target/release/krx-run --batch weather --out out/weather
./target/release/krx-run --workers 8 --out out # explicit worker count
```

Worker sizing is RAM-grounded: `workers = clamp(MemAvailable_MB / 256, 1, 32)`
(see `krx-scrapers/src/workers.rs`). Default is derived from `/proc/meminfo`;
`--workers` overrides. Per-host politeness is shared across all workers —
rate limits, crawl delays, and backoff stay coordinated.

Outputs: `receipts.jsonl` (one per fetch), `items.jsonl` (deduped), `provenance.jsonl`, `seen.jsonl`.

## Source table

`krx-scrapers/data/sources.json` — 144 rows, every URL verified live 2026-10-06
(see `tools/sources-verified.json`, `tools/sources-v2-verified.json`).
Regenerate: `tools/gen_sources.py` → `tools/verify_urls.py`.

## Receipts

Every fetch emits a JSONL receipt: scraper id, URL, timestamp, status, bytes,
blake2b-256 content hash, duration, error, robots decision, framework version.
`receipt.verify()` recomputes the id — tampering is detectable.
