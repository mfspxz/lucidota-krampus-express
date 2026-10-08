#!/usr/bin/env python3
"""Assemble final data/sources.json: 144 verified scrapers, 12 per category.

Selection: verified-OK pools (v1 GET-rescued + v2 + v3), dedup by URL,
12 per category in fixed priority order. Writes:
- krx-scrapers/data/sources.json (embedded in the crate)
- tools/sources-final.json (audit trail with verification evidence)
"""
import json, os

BASE = os.path.expanduser("~/workspace/krampus-express/tools")
KRX = os.path.expanduser("~/workspace/krampus-express/krx-scrapers/data")

# category -> ordered preference of ids (first 12 verified win)
WANT = {
 "news": ["news-cbc-top","news-cbc-bc-alt","news-bbc-world","news-bbc-top","news-cbc-world",
          "news-npr","news-guardian-world","news-aljazeera","news-dw","news-propublica",
          "news-straight","news-democracy-now","news-ap-alt","news-euronews","news-nbc"],
 "gov-data": ["govdata-usgs-quake","govdata-fedregister","govdata-worldbank-pop",
          "govdata-socrata-catalog","govdata-nyc-views","govdata-ckan-canada",
          "govdata-gbif","govdata-openfda","govdata-datagovuk","govdata-toronto",
          "govdata-usgs-m5","govdata-gbif-occ","govdata-fedregister-agencies","govdata-wb-gdp"],
 "grants": ["grants-mitacs","grants-fundsforngos","grants-vancouver-fdn","grants-npq",
          "grants-philanthropist","grants-grantwatch","grants-canada-news","grants-ec",
          "grants-univaffairs","grants-cfi","grants-calgaryfdn","grants-ottawafdn",
          "grants-nserc-page","grants-futurepreneur","grants-bdc","grants-pmo","grants-startupcanada"],
 "real-estate": ["re-housingwire","re-curbed","re-canadian-real-estate","re-creb",
          "re-shelterforce","re-calculatedrisk","re-eyeonhousing","re-nar",
          "re-census-housing","re-bcrea","re-crea","re-fhfa","re-jchs","re-urban","re-mba","re-nahb","re-corelogic","re-huduser","re-firstam","re-attom","re-fanniemae","re-freddiemac","re-mnd"],
 "marketplace": ["mkt-rfd","mkt-slickdeals","mkt-bensbargains","mkt-dealnews","mkt-dansdeals",
          "mkt-retailmenot","mkt-ebay-deals","mkt-camel","mkt-bcauction","mkt-gizmodo-deals",
          "mkt-dealcatcher","mkt-rfd-main","mkt-woot","mkt-techbargains","mkt-1saleaday","mkt-slickdeals-forum","mkt-dealmoon","mkt-cheapassgamer","mkt-gottadeal","mkt-offers","mkt-coupons","mkt-fatwallet","mkt-logicbuy","mkt-dealigg","mkt-rakuten","mkt-swagbucks"],
 "events": ["evt-miss604","evt-ubc","evt-vag","evt-science-world","evt-vanfolkfest",
          "evt-push-festival","evt-dancehouse","evt-billboard-events","evt-cultch",
          "evt-balletbc","evt-vso","evt-nvcl"],
 "transit": ["trn-buzzer","trn-transitapp-blog","trn-humantransit","trn-streetsblog",
          "trn-railway-news","trn-transportpolitic","trn-metro-mag",
          "trn-ttc-gtfs","trn-bcferries","trn-apta","trn-intelligent","trn-globalrail","trn-railjournal","trn-railwaygazette","trn-pedobs","trn-seattletransit"],
 "weather": ["wx-om-vancouver","wx-om-newwest","wx-om-victoria","wx-om-calgary","wx-om-toronto",
          "wx-om-montreal","wx-om-ottawa","wx-om-halifax","wx-om-edmonton","wx-om-winnipeg",
          "wx-om-quebec","wx-om-whitehorse"],
 "legal": ["leg-eff","leg-techdirt","leg-scotusblog","leg-bccla","leg-canadianlawyer",
          "leg-scc","leg-aclu","leg-slaw","leg-justsecurity","leg-emptywheel",
          "leg-fedregister-rules","leg-canada-justice"],
 "tech": ["tech-hn-front","tech-hn-new","tech-phoronix","tech-osnews","tech-ars","tech-verge","tech-techcrunch",
          "tech-wired","tech-mittr","tech-githubblog","tech-rustblog","tech-cfblog","tech-soblog"],
 "jobs": ["job-wwr-prog","job-wwr-design","job-wwr-all","job-workingnomads","job-hn-hiring",
          "job-bc-gov","job-canada-psc","job-jobbank","job-jobspresso","job-smashing",
          "job-remotive","job-himalayas","job-nofluff","job-arcdev","job-bcjobs","job-themuse","job-glassdoor","job-ziprecruiter","job-monster","job-careerbuilder","job-dice","job-careerjet","job-mediabistro","job-krop",
          "job-jobbank-news","job-flexjobs","job-ottawa-startup"],
 "community": ["com-miss604","com-via","com-dailyhive","com-citynews","com-newwestrecord",
          "com-hackvan","com-vhs","com-burnabynow","com-richmond-news","com-delta-optimist","com-peacearchnews","com-nsnews","com-tricitynews","com-surreyleader","com-vanobserver"],
}

def load_verified(path):
    try:
        return {r["id"]: r for r in json.load(open(path)) if r.get("ok")}
    except FileNotFoundError:
        return {}

def main():
    pool = {}
    for f in ["sources-verified.json", "sources-v2-verified.json", "sources-v3-verified.json"]:
        pool.update(load_verified(f"{BASE}/{f}"))
    final, audit = [], []
    seen_urls = set()
    for cat, pref in WANT.items():
        chosen = []
        for id_ in pref:
            r = pool.get(id_)
            if r and r["url"] not in seen_urls:
                chosen.append(r)
                seen_urls.add(r["url"])
            if len(chosen) == 12:
                break
        if len(chosen) != 12:
            print(f"SHORT {cat}: {len(chosen)}/12")
        for r in chosen:
            row = {"id": r["id"], "category": r["category"], "name": r["name"],
                   "url": r["url"], "parser": r["parser"]}
            if r["id"].startswith("wx-om-"):
                row["access"] = {"public_api": {"terms_url": "https://open-meteo.com/en/terms"}}
            final.append(row)
            audit.append({**final[-1], "verified_http": r["http"], "verified_bytes": r.get("size")})
    assert len(final) == 144, f"got {len(final)}"
    json.dump(final, open(f"{KRX}/sources.json", "w"), indent=1)
    json.dump(audit, open(f"{BASE}/sources-final.json", "w"), indent=1)
    print(f"assembled {len(final)} scrapers -> {KRX}/sources.json")

if __name__ == "__main__":
    main()
