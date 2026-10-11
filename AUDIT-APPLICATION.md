# Brutal-audit application — krampus-express (slice 2/8, 2026-10-10)

## 1. Scope + commits

- Repo: `~/workspace/krampus-express`
- Commits:
  - `6048759` — R-6: delete `audit_request`, README corrected
  - `0c29cec` — R-8: `krx-provenance` declared honestly-unsigned

## 2. R-1

The SPREE-REDTEAM-A2 "PROVEN + FIXED" claims are instance-only:

- RT-A2-001 receipt chaining
- RT-A2-002 `re_enable` operator gate
- RT-A2-003 dedup ID validation
- RT-A2-004 scheduler state validation
- RT-A2-005 BanMath `RwLock`
- RT-A2-006 URL param sorting
- RT-A2-007 audit `sneak_mode` param

Each was verified by the spree's own new unit tests; no dedicated re-attack wave has occurred since 2026-10-09. "All 67/72 tests green" claims are instance-only for those runs.

## 3. R-2

Honest bounds pre-existing and kept.

- `krx-redteam` battery docstring states its success criteria: no panic, no hang, bounded memory; parser returns empty or partial items; receipt path still works.
- The RT-A2-001 fix documents its own bound: chaining does NOT prevent forgery; anyone can mint valid receipts via public `Receipt::new`; true forgery resistance requires HMAC signing with a secret key (needs key management, out of scope for the spree); the chain protects against corruption, bugs, and deletion — the realistic threat model for a scraper on trusted infrastructure.
- `sneak.rs` marks full JS-challenge execution as NOT in pure Rust — marked, not faked.

No new bounds needed.

## 4. R-3

`oob-heads/krampus-express.json` created. Measured 2026-10-10: no persisted production hash chain exists in this repo. `krx-core` `Receipt` has `verify_chain()` and `prev_receipt_id` (RT-A2-001 fix); `krx-etl` has sealed `StageReceipt` with chain links; but no `receipts.jsonl` or persisted run manifest exists on disk. The chain machinery is verified by unit tests only, not by a production log. Nothing here is called tamper-evident. Same-VM limitation documented for when a production chain lands.

## 5. R-4

Backlog triage.

- RT-A2-001 residual (receipt forgery: public `Receipt::new` mints valid receipts; chaining detects corruption and deletion but not forgery; HMAC signing needs key management, out of scope for the spree) → WONT-FIX with complexity budget: signing requires key management plus Zack's key decisions; quoted as a keyed-signing lane, revisit when key infrastructure exists.
- All other RT-A2 findings have fixes landed and tested. No standing HIGH defects.

## 6. R-5

N/A. `normalize_url` param sorting is deterministic canonicalization, not a denylist or signature game. No strip lists or deny lists exist in this repo.

## 7. R-6

DELETED this pass. `krx-hardening::audit_request` returned violation strings with ZERO production callers (only its own unit tests) and no enforcement gate, while the README claimed it "rejects impersonation/bypass". Per R-6 (wire a consumer+gate or DELETE): deleted the function and its two dedicated tests; kept the identified-UA construction (`IDENTIFIED_UAS`, `ua_for_host`, `honest_headers`) — construction, not detection; corrected the README (commit `6048759`). Tests after deletion: `krx-hardening` 1/1 green.

## 8. R-7

`krx-redteam` `run_battery` is a property suite (adversarial inputs; invariants: no panic, no hang, bounded memory, parser returns empty or partial items, receipt path still works) — the inline test module is labeled PROPERTY as of the second sweep. Inline unit tests elsewhere are mixed property/change-detection. Policy documented: property expectations must never be rewritten to match behavior changes without adversarial sign-off.

## 9. R-8

`krx-provenance` `lib.rs` now declares records UNSIGNED (commit `0c29cec`): `content_hash` and `verify_identity()` bind the item to the consumed bytes; verification power = reproducibility, never producer authentication. `krx-core` `Receipt` chaining is likewise unsigned (RT-A2-001 honest limitation already documented in SPREE-REDTEAM-A2).

## 10. R-9

Schemas frozen in Rust types: `Receipt` with `prev_receipt_id: Option<String>`; `StageReceipt`; `Normalization` with version `'1'` recorded on every record (old receipts stay interpretable across bumps); `DefenseLimits` struct. No prose-status fields. `DedupStore` validates 64-hex IDs on load and rejects malformed lines with a warning count.

## 11. R-10

SPREE-REDTEAM-A2.md and SPREE-SUMMARY-A1.md are dated post-hoc records (archival after 2026-10-09). KRAMPUS_EXPRESS_WHITEPAPER.md is a dated whitepaper (archival).

## 12. R-11

UNKNOWN list:

- (a) whether `krx-run` receipt chaining is exercised in any production run (no persisted `receipts.jsonl` found);
- (b) re-attack status of all RT-A2 fixes since 2026-10-09;
- (c) `KRAMPUS_OPERATORS` allowlist membership in any deployment (env-dependent);
- (d) sneak-thru full JS-challenge behavior (marked not-in-Rust).

## 13. R-12

Grep for `probably`/`likely`/`seems` across repo docs found no unsourced footnotes.

## 14. Commits + tests

Commits: `6048759`, `0c29cec`. Tests measured 2026-10-10: `krx-hardening` 1/1 green; `krx-provenance` 1/1 green.

## 15. Wont-fix list

RT-A2-001 receipt-forgery residual — needs a keyed-signing lane.

## BRUTAL-AUDIT ROLLOUT ROUND 2 — LANE 1 (2026-10-10)

**Scope:** resolve organelle-host/hmac build collision + CallOk API fallout.
**Pin strategy:** hmac 0.12.1 estate-wide — see `~/workspace/dogfood/audit/rollout/HMAC-PIN-STRATEGY.md`.

**This repo:**
- Commit(s): c255127
- Tests: krx-organelles 9/9
- Change: Test double NullHost missing P1-added HostRef methods (E0046): added deny-all approve_write_path + approve_egress.
- Method: mechanical, test-only, zero behavior change. Selective staging; lane WIP (if any) left untouched.
