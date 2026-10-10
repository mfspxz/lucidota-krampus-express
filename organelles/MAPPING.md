# krampus-express — organelle mapping decisions

3.6 GB scraper fleet ("Krampus Express": B-FIN sprint, TINSEL scrapers, LUCI_FOREMAN
voice control). 15 workspace crates. Migration reviewed 2026-10-10 under the
corrected doctrine (decompose ACTUAL capabilities; map-or-design per unit, justified).

Five capability units with real seams. Prior wave-4a work had already migrated
`krx-extract` and `krx-normalize` (codons `kx`, `kn`) into `krx-organelles`;
this migration extends that crate with the remaining three natural units.

## Capability units found (from crate layout + actual code)

| Unit | Source | Codon | Ops | Decision |
|---|---|---|---|---|
| Feed/JSON/HTML parsing | `krx-core/src/item.rs` (`parse_feed`, `parse_json_api`, `parse_html_list` — pure) | `kx` | `extract_feed`, `extract_json`, `extract_html` | **Bespoke** (`kx`). Justification: Krampus-specific item parsing (RSS/Atom → canonical `Item` with content-addressed id, CSS-selector HTML lists). `ref-scrape-extract` is fetch+extract from live URLs; this is pure parse of already-fetched bytes. No network in the organelle — the fetch half stays outside. |
| Canonical normalization + identity | `krx-core/src/item.rs` (`Item::rebuild` → `verify_identity`, blake2b-256 over canonical payload) | `kn` | `normalize` | **Bespoke** (`kn`). Justification: Krampus's exact canonicalization pipeline (whitespace/url/title rules) + identity re-derivation. `ref-hash-seal` only hashes; this *rebuilds through the domain pipeline* and asserts identity. |
| Scraper fleet registry | `krx-scrapers/src/lib.rs` (`all_sources` — 144 embedded verified sources, `batch`, `batch_summaries`) | `ks` | `sources`, `batch`, `batch_summaries` | **Bespoke** (`ks`). Justification: the fleet table itself is the capability — which 144 sources exist, their parser kinds, batching by category. No ref organelle models a source registry. |
| Polite dispatch scheduling | `krx-scheduler/src/lib.rs` (`Scheduler`: `due`, `record_success`, `record_failure`, `state`; deterministic (next_run, scraper_id) ordering; exponential backoff cap interval*8) | `kd` | `due`, `state`, `record_success`, `record_failure` | **Bespoke** (`kd`). Justification: scheduler state machine with backoff semantics is a distinct capability from the registry (`ks` answers *what exists*; `kd` answers *what runs next and when*). No ref organelle schedules. `due`/`state` ReadOnly; `record_*` Write under `kd.write`. |
| ETL evidence: dedup + sealed runs | `krx-dedup` (`DedupStore::check_new` — identity-based, blake2b-256 seen-set) + `krx-etl` (`RunManifest::seal`/`verify`, `StageReceipt::seal`) | `ke` | `dedup_check`, `dedup_len`, `seal_run`, `verify_run` | **Bespoke** (`ke`). Justification: the *evidence half* of the ETL pipeline — dedup filter + hash-chained run manifests. `ref-hash-seal` seals one payload; this seals a *run* (run_id + stage receipts + manifest hash chain) and verifies it. `dedup_check` Write under `ke.write`; `seal_run`/`verify_run` ReadOnly/Proven. |

## Why five organelles, not one

The seams are real and already exist as crates: `krx-scrapers` (registry),
`krx-scheduler` (timing state), `krx-dedup` + `krx-etl` receipt/manifest layer
(evidence), `krx-core` item pipeline (parse/normalize). Collapsing them would
merge stateless pure functions with stateful schedulers and the dedup seen-set
— different mutation classes, different authority valences, different failure
modes. Each organelle owns exactly one crate's capability surface.

## Deliberate exclusions

- **Actual fetching** (`krx-scrapers/src/workers.rs`, reqwest): needs network;
  organelles here are network-none. The fetch half stays outside the organelle
  boundary. `ks.batch` tells you *what* to fetch; something else fetches it.
- **Typed ETL pipeline stages** (`krx-etl/src/pipeline.rs`, `stage.rs`):
  the generic `Pipeline<S: Stage>` runner is a framework, not a capability
  surface; its *evidence outputs* (receipts/manifests) are exposed via `ke`.
- **`krx-redteam`, `krx-exchange`, `krx-hardening`, `krx-health`**: adversarial
  test harness, exchange adapter, hardening checks, health probes — developer/
  operator tooling, not consumer-invoked capabilities. Excluded, recorded.
- **`krx-provenance` internals**: provenance types are consumed *through*
  `kx`/`kn` outputs; not a standalone surface.
- **LUCI_FOREMAN voice control**: needs audio/GPU; cannot run here, excluded.

## Reference-organelle check (all 12 considered)

- `ref-scrape-extract`: closest for `kx`, but it couples fetch+extract over live
  URLs; `kx` is pure parse of supplied bytes (network-none by design). Genuinely
  different contract → bespoke.
- `ref-hash-seal`: seals a payload; `kn` rebuilds through a domain pipeline
  and re-derives identity, `ke` seals *runs* with manifest chains. Both do more
  than seal → bespoke.
- `ref-kv-store`: `kd`'s scheduler state is not a generic KV — backoff
  transitions are the capability. Bespoke.
- `ref-json-validate`, `ref-text-transform`, `ref-time-oracle`, `ref-geo-point`,
  `ref-ledger-append`, `ref-notify`, `ref-model-call`, `ref-file-cas`,
  `ref-http-fetch`: no overlap with any unit.
- Verdict: five bespoke organelles. Nothing reinvented that already existed.

## Codon collision check

`kx`, `kn` pre-existed from the earlier wave-4a pass. New: `ks`, `kd`, `ke`.
Checked against the reserved set (refs: fc,gp,hs,hf,jv,kv,la,mc,nt,se,tt,to;
migrated: ad,at,ay,bc,bd,be,bg,bi,bk,bm,br,bs,bv,ce,cm,co,dg,ex,fd,fs,ip,ir,lc,
ld,lg,lt,lx,or,pa,pc,pj,pv,rt,sl,sm,sy,tj,tm,up,va,vf,vm,vp,yp,no,ca,wg,wp,ne,
na,ai,lv,lq,me,af,ge,gr,gi). No collisions.

## Execution facts

- `kx`, `ks`: ReadOnly, Proven (pure; embedded verified table). Network none.
- `kn`: ReadOnly, Proven (deterministic rebuild; identity assert).
- `kd`: Candidate (stateful scheduler; deterministic ordering, backoff).
  `due`/`state` ReadOnly; `record_success`/`record_failure` Write (`kd.write`).
- `ke`: `dedup_check` Write (`ke.write`, seen-set mutates); `dedup_len`,
  `seal_run`, `verify_run` ReadOnly/Proven.
- No secrets in manifests (capability names only). No key material anywhere.
- Receipts: content-addressed sha256, chained; `verify_chain` green in tests.
- Lockfile note: `cargo update -p hmac --precise 0.12.1` was required —
  organelle-host pins `hmac = "=0.12.1"` (digest-0.10 compatible) but the
  krampus lock was stale at 0.13.0 (incompatible with sha2 0.10). Build failed
  until the lock was updated. Other repos' locks may carry the same staleness.

## Tests

- `krx-organelles`: 9 tests green (register→call→verify_chain across all five,
  per-organelle host roundtrips, manifest validation, static-JSON match).
- Full workspace suite: run in background at commit time; result recorded below.
