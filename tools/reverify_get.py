#!/usr/bin/env python3
"""Re-verify failed URLs with GET (some servers reject HEAD)."""
import json, os, subprocess, time

UA = "KrampusExpress/0.1 (+https://cutecity.cc)"
BASE = os.path.expanduser("~/workspace/krampus-express/tools")
v = json.load(open(f"{BASE}/sources-verified.json"))
bad = [r for r in v if not r["ok"]]

out = []
for r in bad:
    url = r["url"]
    try:
        p = subprocess.run(
            ["curl", "-s", "-o", "/dev/null", "-w", "%{http_code} %{size_download} %{content_type}",
             "-L", "--max-time", "20", "-A", UA, url],
            capture_output=True, text=True, timeout=30)
        code, size, ctype = (p.stdout.strip().split(" ", 2) + ["", ""])[:3]
    except Exception as e:
        code, size, ctype = "EXC", "0", str(e)[:40]
    ok = code == "200" and size != "0"
    out.append({"id": r["id"], "url": url, "http": code, "size": size, "ctype": ctype, "ok": ok})
    print(f"{'OK ' if ok else 'FAIL'} {code:>4} {size:>9} {r['id']}")
    time.sleep(0.7)

json.dump(out, open(f"{BASE}/reverify-get.json", "w"), indent=1)
print(f"\n{sum(1 for r in out if r['ok'])}/{len(out)} rescued by GET")
print("STILL BAD:", [r["id"] for r in out if not r["ok"]])
