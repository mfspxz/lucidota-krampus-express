[Active R&D Lab] — no CI runs on record; active development, expect rough edges.

# Krampus Express — aggressive scraper fleet

Rust-first scraper framework + 144-scraper fleet. Built 2026-10-06 (krx-001..022 slice of master-scaffold).
Throttle flipped 2026-10-08 per his veto: default AGGRESSIVE, ban math measures the rate.

## Crates

| Crate | Item | What |
|---|---|---|
| krx-core | krx-001 | Framework: `KrampusClient`, `Receipt` (blake2b-256, tamper-evident), `SourceSpec`, pure parsers (feed/json/html/text), `Politeness` (tunable throttle: aggressive/standard/polite, default aggressive), `BanMath` (per-host AIMD rate control), `SneakSession` (Cloudflare-sneak-thru: rotating UA + cookie jar + challenge retry) |
| krx-provenance | krx-002 | `Provenance` (item→receipt→content hash), named normalization pipeline v1, `verify_identity()` |
| krx-scheduler | krx-003 | Fixed-interval polite scheduler, deterministic due order, per-scraper exponential backoff, JSON state |
| krx-dedup | krx-004 | Content-addressed dedup (cross-scraper collapse), crash-safe JSONL seen-set |
| krx-scrapers | krx-005..016 | 144 scrapers as embedded data (`data/sources.json`), 12 batches × 12; `krx-run` binary |
| krx-health | krx-18 | Health monitor: ingests receipts, auto-disables at 5 consecutive failures, tampered receipts rejected, operator re-enable only |
| krx-hardening | krx-19 | Honest-only hardening: identified UA variants, no browser spoofing; `audit_request()` REMOVED 2026-10-10 (R-6: detector with no consumer — see AUDIT-APPLICATION.md) |
| krx-exchange | krx-20 | `res_scraper` Exchange resource doc + `tools/register_exchange.py` |
| krx-redteam | krx-21 | 11-case adversarial battery (entity bombs, deep nesting, sibling bombs, binary bodies) — all clean |
| krx-organelles | krx-22 | `kx` (extract) + `kn` (normalize) native organelles on the organelles-domain host |

## Throttle (tunable knob, default aggressive — his veto 2026-10-08)

- **Aggressive (default):** no robots.txt fetch, no crawl-delay, no delay floor.
  Disallow is ignored — but recorded honestly on the receipt (`robots_ok=false`).
- **Standard:** robots.txt honored, crawl-delay honored, 250ms floor.
- **Polite:** old behavior — robots.txt enforced, 2s floor.
- 429/503 → exponential backoff per host (cap 10 min) in ALL modes — ban math needs the signal.
- **Ban math** (`krx-core/src/banmath.rs`): per-host AIMD rate controller. 2xx shrinks the
  interval toward 50ms; 429/503 doubles it toward 300s; 403+challenge markers route to
  sneak-thru instead of counting as a ban. His question answered in code:
  "how many /s calls does that get the website" → measured, not guessed.
- **Sneak-thru** (`krx-core/src/sneak.rs`, `--sneak` flag): his cloudscraper design ported —
  rotating real-browser UAs, cookie jar (cf_clearance round-trips), Cloudflare challenge-page
  detection + UA-rotate-and-retry. Honest boundary: full JS-challenge execution is NOT in
  pure Rust (needs a headless-browser lane) — marked, not faked.
- Override: `KRAMPUS_THROTTLE=aggressive|standard|polite`, `KRAMPUS_MIN_DELAY_MS=<n>`,
  or `krx-run --throttle <mode> --sneak`.
- 25s timeout, 2MB body cap. $0: cargo + free feeds/APIs only, no keyed services.
- Note: `krx-hardening::audit_request` was DELETED 2026-10-10 (R-6 brutal-audit):
  it had no consumer and no enforcement gate — a detector presented as a
  control. The honest-UA doctrine survives as construction (IDENTIFIED_UAS,
  honest_headers), not detection.

## Running the fleet

```bash
cargo build --release
./target/release/krx-run --out out            # all 144
./target/release/krx-run --batch weather --out out/weather
./target/release/krx-run --workers 8 --out out # explicit worker count
./target/release/krx-run --throttle polite --out out   # old polite behavior
./target/release/krx-run --sneak --out out     # sneak-thru sessions on
```

Worker sizing is RAM-grounded: `workers = clamp(MemAvailable_MB / 256, 1, 32)`
(see `krx-scrapers/src/workers.rs`). Default is derived from `/proc/meminfo`;
`--workers` overrides. Throttle state (ban-math rates, 429/503 backoff) is shared
across all workers — coordinated, not per-thread.

Outputs: `receipts.jsonl` (one per fetch), `items.jsonl` (deduped), `provenance.jsonl`, `seen.jsonl`.

## Source table

`krx-scrapers/data/sources.json` — 144 rows, every URL verified live 2026-10-06
(see `tools/sources-verified.json`, `tools/sources-v2-verified.json`).
Regenerate: `tools/gen_sources.py` → `tools/verify_urls.py`.

## Receipts

Every fetch emits a JSONL receipt: scraper id, URL, timestamp, status, bytes,
blake2b-256 content hash, duration, error, robots decision, framework version.
`receipt.verify()` recomputes the id — tampering is detectable.
