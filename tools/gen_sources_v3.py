#!/usr/bin/env python3
"""v3 candidates to fill remaining gaps: community+2, gov-data+2, grants+5,
jobs+6, marketplace+2, news+1, real-estate+3, transit+2 = 23 needed."""
import json, os

V3 = [
# community (need 2)
("com-nsnews","community","North Shore News","https://www.nsnews.com/rss","feed"),
("com-tricitynews","community","TriCity News","https://www.tricitynews.com/rss","feed"),
("com-surreyleader","community","Surrey Now-Leader","https://www.surreynowleader.com/rss","feed"),
("com-vanobserver","community","Vancouver Observer","https://www.vancouverobserver.com/feed","feed"),
# gov-data (need 2)
("govdata-wb-gdp","gov-data","World Bank GDP Canada","https://api.worldbank.org/v2/country/CAN/indicator/NY.GDP.MKTP.CD?format=json&per_page=5","json_api"),
("govdata-usgs-m5","gov-data","USGS M5+ Quakes","https://earthquake.usgs.gov/fdsnws/event/1/query?format=geojson&limit=5&minmagnitude=5&orderby=time","json_api"),
("govdata-gbif-occ","gov-data","GBIF Occurrences","https://api.gbif.org/v1/occurrence/search?limit=5","json_api"),
("govdata-fedregister-agencies","gov-data","Federal Register Agencies","https://www.federalregister.gov/api/v1/agencies.json?per_page=5","json_api"),
# grants (need 5)
("grants-univaffairs","grants","University Affairs","https://www.universityaffairs.ca/feed/","feed"),
("grants-cfi","grants","Canada Foundation for Innovation","https://www.innovation.ca/feed","feed"),
("grants-nserc-page","grants","NSERC Site","https://www.nserc-crsng.gc.ca/index_eng.asp","text"),
("grants-sshrc-page","grants","SSHRC Site","https://www.sshrc-crsh.gc.ca/home-accueil-eng.aspx","text"),
("grants-calgaryfdn","grants","Calgary Foundation","https://www.calgaryfoundation.org/feed","feed"),
("grants-ottawafdn","grants","Ottawa Community Foundation","https://www.ottawacommunityfoundation.ca/feed","feed"),
# jobs (need 6)
("job-remotive","jobs","Remotive","https://remotive.com/remote-jobs/rss-feed","feed"),
("job-wwr-all","jobs","We Work Remotely All","https://weworkremotely.com/remote-jobs.rss","feed"),
("job-jobbank-news","jobs","Job Bank News","https://www.jobbank.gc.ca/news","text"),
("job-bcjobs","jobs","BC Jobs","https://www.bcjobs.ca/rss","feed"),
("job-nofluff","jobs","No Fluff Jobs","https://nofluffjobs.com/rss","feed"),
("job-ottawa-startup","jobs","Ottawa Startups Jobs","https://www.ottawastartupsjobs.com/rss","feed"),
("job-himalayas","jobs","Himalayas","https://himalayas.app/jobs/rss","feed"),
("job-arcdev","jobs","Arc.dev Jobs","https://arc.dev/jobs/rss","feed"),
# marketplace (need 2)
("mkt-rfd-main","marketplace","RedFlagDeals Main","https://www.redflagdeals.com/feed/forums/9","feed"),
("mkt-woot","marketplace","Woot","https://www.woot.com/feed","feed"),
("mkt-1saleaday","marketplace","1SaleADay","https://www.1saleaday.com/feed","feed"),
("mkt-techbargains","marketplace","TechBargains","https://www.techbargains.com/feed","feed"),
# news (need 1)
("news-cbc-world","news","CBC World","https://www.cbc.ca/webfeed/rss/rss-world","feed"),
("news-bbc-top","news","BBC Top Stories","https://feeds.bbci.co.uk/news/rss.xml","feed"),
("news-euronews","news","Euronews","https://www.euronews.com/rss","feed"),
# real-estate (need 3)
("re-crea","real-estate","CREA","https://www.crea.ca/feed","feed"),
("re-fhfa","real-estate","FHFA","https://www.fhfa.gov/rss","feed"),
("re-jchs","real-estate","Harvard JCHS","https://www.jchs.harvard.edu/feed","feed"),
("re-urban","real-estate","Urban Institute","https://www.urban.org/rss.xml","feed"),
("re-mba","real-estate","Mortgage Bankers Assoc","https://www.mba.org/rss","feed"),
# transit (need 2)
("trn-apta","transit","APTA","https://www.apta.com/rss","feed"),
("trn-intelligent","transit","Intelligent Transport","https://www.intelligenttransport.com/feed/","feed"),
("trn-globalrail","transit","Global Railway Review","https://www.globalrailwayreview.com/feed/","feed"),
("trn-railjournal","transit","Rail Journal","https://www.railjournal.com/rss","feed"),
]

if __name__ == "__main__":
    base = os.path.expanduser("~/workspace/krampus-express/tools")
    out = [{"id": i, "category": c, "name": n, "url": u, "parser": p} for (i, c, n, u, p) in V3]
    json.dump(out, open(f"{base}/sources-v3-candidates.json", "w"), indent=1)
    print(f"{len(out)} v3 candidates")
