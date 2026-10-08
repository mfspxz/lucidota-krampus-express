#!/usr/bin/env python3
"""Verify v2 candidates with GET. Writes sources-v2-verified.json."""
import json, os, subprocess, time

UA = "KrampusExpress/0.1 (+https://cutecity.cc)"
BASE = os.path.expanduser("~/workspace/krampus-express/tools")
cands = json.load(open(f"{BASE}/sources-v2-candidates.json"))

out = []
for s in cands:
    url = s["url"]
    try:
        p = subprocess.run(
            ["curl", "-s", "-o", "/dev/null", "-w", "%{http_code} %{size_download}",
             "-L", "--max-time", "20", "-A", UA, url],
            capture_output=True, text=True, timeout=30)
        code, size = (p.stdout.strip().split(" ") + ["0"])[:2]
    except Exception:
        code, size = "EXC", "0"
    ok = code == "200" and size != "0"
    out.append({**s, "http": code, "size": size, "ok": ok})
    print(f"{'OK ' if ok else 'FAIL'} {code:>4} {size:>9} {s['id']}")
    time.sleep(0.7)

json.dump(out, open(f"{BASE}/sources-v2-verified.json", "w"), indent=1)
print(f"\n{sum(1 for r in out if r['ok'])}/{len(out)} OK")
print("BAD:", [r["id"] for r in out if not r["ok"]])
