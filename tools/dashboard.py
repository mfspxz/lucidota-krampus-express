#!/usr/bin/env python3
"""krx-17 milestone dashboard: summarize a krx-run output dir.
Usage: dashboard.py <out-dir>
Prints per-batch and fleet totals from receipts.jsonl + items.jsonl."""
import json, os, sys
from collections import defaultdict

def main():
    out = sys.argv[1] if len(sys.argv) > 1 else "out"
    receipts = [json.loads(l) for l in open(f"{out}/receipts.jsonl") if l.strip()]
    items = [json.loads(l) for l in open(f"{out}/items.jsonl") if l.strip()]
    ok = sum(1 for r in receipts if not r["error"] and r["status_code"] and 200 <= r["status_code"] < 300)
    print(f"=== KRAMPUS EXPRESS MILESTONE (krx-17) ===")
    print(f"scrapers run : {len(receipts)}")
    print(f"green        : {ok}")
    print(f"failed       : {len(receipts) - ok}")
    print(f"items (dedup): {len(items)}")
    by_cat = defaultdict(lambda: [0, 0, 0])  # ok, fail, items
    for r in receipts:
        good = not r["error"] and r["status_code"] and 200 <= r["status_code"] < 300
        by_cat[r["category"]][0 if good else 1] += 1
    # items per category via provenance
    prov = defaultdict(int)
    try:
        for l in open(f"{out}/provenance.jsonl"):
            if l.strip():
                prov[json.loads(l)["provenance"]["category"]] += 1
    except FileNotFoundError:
        pass
    print(f"\n{'batch':<12}{'ok':>5}{'fail':>6}{'items':>8}")
    for cat in sorted(by_cat):
        o, f, _ = by_cat[cat]
        print(f"{cat:<12}{o:>5}{f:>6}{prov.get(cat, 0):>8}")
    bad = [r for r in receipts if r["error"] or not (r["status_code"] and 200 <= r["status_code"] < 300)]
    if bad:
        print("\nfailed scrapers:")
        for r in bad[:30]:
            print(f"  {r['scraper_id']}: {r['error'] or r['status_code']}")

if __name__ == "__main__":
    main()
