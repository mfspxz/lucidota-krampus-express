#!/usr/bin/env python3
"""Register res_scraper with the Exchange governor (krx-020).

Enters as DISCOVERED — a listing, never capacity. Evidence tiers are earned
through the normal ladder. Safe to re-run (idempotent-ish: governor dedups
by provider_id).
"""
import json
import os
import urllib.request

EXCHANGE = "https://lucidota-exchange.cutecity.workers.dev"
KEY = open(os.path.expanduser("~/.exchange_key")).read().strip()


def xchg(method, path, body=None):
    data = json.dumps(body).encode() if body is not None else None
    req = urllib.request.Request(
        EXCHANGE + path, data=data, method=method,
        headers={"Content-Type": "application/json",
                 "Authorization": f"Bearer {KEY}",
                 "User-Agent": "krampus-express-registration/0.1"},
    )
    with urllib.request.urlopen(req, timeout=30) as r:
        return json.loads(r.read())


BODY = {
    "provider_id": "krampus-express",
    "provider_name": "Krampus Express scraper fleet",
    "resource": True,
    "notes": ("144-scraper polite fleet (RSS/Atom + keyless JSON APIs, 12 categories). "
              "robots.txt enforced, per-host rate limits, receipt per fetch, "
              "health monitor auto-disables dead scrapers. "
              "Capability: fetch(scraper_id). Quota isolated per target host. $0."),
    "evidence_source": "krampus-builder-2026-10-06",
}


def main():
    try:
        res = xchg("GET", "/v1/resources")
        existing = {r.get("provider") or r.get("provider_id") for r in res.get("resources", [])}
    except Exception as e:
        print(json.dumps({"error": f"list failed: {e}"[:160]}))
        return 1
    if "krampus-express" in existing:
        print(json.dumps({"status": "already-registered"}))
        return 0
    try:
        r = xchg("POST", "/v1/discover", BODY)
        print(json.dumps({"status": "registered", "response": r})[:500])
    except Exception as e:
        print(json.dumps({"error": f"discover failed: {e}"[:160]}))
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
