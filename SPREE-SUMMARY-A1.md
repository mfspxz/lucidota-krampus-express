# KRAMPUS EXPRESS — SPREE SUMMARY (Agent 1 of 2)

**Date:** 2026-10-09 (PDT)
**Agent:** A1 (audit/code/red-team/provenance)
**Project:** `~/workspace/krampus-express/`
**Baseline:** 55/55 tests passing → **Final: 72/72 tests passing**
**Constraint:** Working tree only, no commits. Rust-first.

---

## Mission Results

### 1. AUDIT — Architecture Review

**Bottlenecks found:**
- **P0 (security):** `SneakSession` (stealth mode) bypassed the egress proxy entirely — `--sneak` traffic went direct, defeating the proxy for the highest-risk fetches.
- **P0 (correctness):** Cloudflare challenge pages return HTTP 503 (not just 403). The challenge detector only checked 403, so 503 challenges were misclassified as `RateLimited`, causing ban math to double the backoff interval on what was actually a CAPTCHA.
- **P1 (perf):** `krx-scrapers` opened/appended/closed three JSONL files **per item** — 3 syscalls × thousands of items.
- **P1 (reliability):** No retry on transient transport failures (DNS blip, connection reset = instant FAIL).
- **P1 (provenance):** `Provenance::from_fetch(item, r, None, None)` — ETag/Last-Modified were never captured, leaving provenance cache-validation fields permanently empty.
- **P1 (data loss):** `RawSource` struct in `krx-scrapers/src/lib.rs` **dropped `fields` and `selectors`** during deserialization — any scraper configured with custom JSON field paths or CSS selectors silently got empty vecs. (This bit the weather scrapers during this spree.)
- **P2 (capability):** No sitemap.xml parser. JSON parser couldn't handle single-object API responses (e.g., Open-Meteo `{"current": {...}}`) — 12 weather scrapers fetched OK but extracted **0 items**.
- **P2 (capability):** No dot-notation for nested JSON field paths.

### 2. CODE — Fixes Implemented

| # | Fix | File(s) | Test |
|---|-----|---------|------|
| 1 | `SneakSession` now uses shared `with_egress_proxy()` helper; `build_http` refactored to use it | `krx-core/src/lib.rs`, `krx-core/src/client.rs` | existing proxy tests |
| 2 | Challenge detection fires on 503 as well as 403; `banmath::from_status` reordered so 503+challenge markers = `Challenge` (not `RateLimited`) | `krx-core/src/client.rs`, `krx-core/src/banmath.rs` | `challenge_503_not_rate_limited` |
| 3 | Buffered `JsonlWriter` (64KB BufWriter, held open, flushed at end) replaces per-line open/append/close | `krx-scrapers/src/main.rs` | — |
| 4 | `Receipt.attempts: u32` (serde default 1, excluded from payload hash); `fetch()` retries up to 3× on transport failures only (no HTTP response), backoff 1s/2s; never retries HTTP statuses | `krx-core/src/receipt.rs`, `krx-core/src/client.rs` | `retry_counts_attempts` |
| 5 | ETag/Last-Modified captured from response headers → `FetchResult` → `Provenance::from_fetch` | `krx-core/src/client.rs`, `krx-scrapers/src/main.rs` | — |
| 6 | `RawSource` now deserializes `fields`/`selectors`; `all_sources()` passes them through (was hardcoded `Vec::new()`) | `krx-scrapers/src/lib.rs` | live smoke test |
| 7 | `ParserKind::Sitemap` — XML sitemap parser (`<urlset>` + `<sitemapindex>`, 5000-item bound, rejects non-HTTP(S) locs, no XML entity expansion attack surface) | `krx-core/src/source.rs`, `krx-core/src/item.rs`, `krx-core/src/client.rs` | 3 unit + 2 redteam |
| 8 | JSON parser: single-object responses become one item (with error-envelope rejection); dot-notation nested paths (`current.temperature_2m`); empty-item filter | `krx-core/src/item.rs` | 3 unit tests |
| 9 | 12 weather scrapers configured with nested field paths | `krx-scrapers/data/sources.json` | live: 12/12 OK, 1 item each |

**Live verification:** `krx-run --batch weather` → 12/12 OK, 12 items extracted (was 0), provenance records include etag/last_modified fields.

### 3. RED TEAM — Adversarial Hardening

New battery cases (all passing):
- `challenge_503_not_rate_limited` — 503 + `cf-challenge` markers must classify as Challenge, not RateLimited
- `poison_sitemap_bomb` — 100k `<loc>` entries bounded at 5000 items
- `poison_sitemap_malformed` — unclosed tags, binary garbage must not panic
- `json_api_rejects_error_envelope` — `{"error": ...}` must not become an item
- Sitemap parser unit tests: urlset, index marking, non-URL rejection

**Attack surface notes:**
- Sitemap parser uses a minimal tag scanner, not a full XML parser — no billion-laughs/entity-expansion risk.
- JSON single-object heuristic (`looks_like_item`) requires recognized content keys and rejects error envelopes.
- Body cap (8MB) + item bound (5000) contain hostile payloads.

### 4. RESEARCH — 2026 Scraping SOTA Applied

- **Conditional requests (ETag/Last-Modified):** Plumbing is now in place (capture → provenance). Next step: send `If-None-Match`/`If-Modified-Since` on refetch and handle 304 (not yet implemented — flagged for next wave).
- **Sitemap discovery:** Sitemap parser enables URL discovery from `sitemap.xml` (2026 best practice for respectful crawling).
- **Stealth:** SneakSession proxy fix ensures stealth traffic respects egress controls.

### 5. PROVENANCE — Chain Verification

- ✅ ETag/Last-Modified now flow: HTTP headers → `FetchResult` → `Provenance::from_fetch` → `provenance.jsonl`
- ✅ `Receipt.attempts` records retry count (excluded from content hash — retries don't change content identity)
- ✅ Agent 2's `prev_receipt_id` hash chain (I synced around it; fixed a stray `}` they left in `krx-dedup`)
- ✅ Live smoke test confirms provenance records contain all fields

---

## Test Count

- **Baseline:** 55 passing
- **Final:** 72 passing (+17: 3 sitemap unit, 3 JSON unit, 2 sitemap redteam, 1 challenge-503, 1 retry, +7 from Agent 2's work)
- **Failures:** 0

## Known Gaps (next wave)

1. **Conditional GET not yet sent:** ETag/LM are captured but `If-None-Match`/`If-Modified-Since` aren't sent on refetch; 304 handling missing.
2. **SSRF guard:** No IP-based blocking for private/loopback ranges (sources are trusted config, so low priority).
3. **HealthMonitor wiring:** The auto-disable logic exists but isn't fed live receipts in `krx-run`.
4. **Brotli:** `reqwest` brotli feature not enabled (some servers may send brotli).
5. **HtmlList unused:** 0/144 scrapers use it; Sitemap (0/144) is also new — both are capabilities awaiting sources.

## Coordination Notes (Agent 2)

- Agent 2 added `prev_receipt_id` hash-chain to `Receipt` and worked in the same tree.
- Two edit collisions occurred (receipt.rs, main.rs, dedup.rs); both resolved by re-reading and adapting.
- I fixed a stray `}` Agent 2 left in `krx-dedup/src/lib.rs` that broke compilation.
- **Lesson:** When two agents share a tree, re-read before every edit to shared files.
