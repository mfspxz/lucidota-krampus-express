#!/usr/bin/env python3
"""Verify candidate source URLs with polite sequential HEAD/GET requests.
Writes tools/sources-verified.json with per-URL status."""
import json, os, subprocess, time

UA = "KrampusExpress/0.1 (+https://cutecity.cc)"
BASE = os.path.expanduser("~/workspace/krampus-express/tools")

with open(f"{BASE}/sources-candidates.json") as f:
    sources = json.load(f)

results = []
for s in sources:
    url = s["url"]
    code, final = "ERR", ""
    try:
        r = subprocess.run(
            ["curl", "-s", "-o", "/dev/null", "-w", "%{http_code} %{url_effective}",
             "-I", "-L", "--max-time", "15", "-A", UA, url],
            capture_output=True, text=True, timeout=25)
        parts = r.stdout.strip().rsplit(" ", 1)
        code = parts[0] if parts else "ERR"
        final = parts[1] if len(parts) > 1 else ""
    except Exception as e:
        code = f"EXC:{e}"
    ok = code in ("200", "301", "302", "303", "307", "308")
    results.append({**s, "http": code, "final_url": final, "ok": ok})
    print(f"{'OK ' if ok else 'FAIL'} {code:>4} {s['id']}")
    time.sleep(0.5)  # polite: 2 req/s max

with open(f"{BASE}/sources-verified.json", "w") as f:
    json.dump(results, f, indent=1)
okn = sum(1 for r in results if r["ok"])
print(f"\n{okn}/{len(results)} OK")
bad = [r["id"] for r in results if not r["ok"]]
print("BAD:", bad)
