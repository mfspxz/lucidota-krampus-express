#!/usr/bin/env python3
"""v2 replacement candidates for the 48 failed URLs. Verify before embedding."""
import json, os

V2 = [
# news replacements (3)
("news-cbc-bc","news","CBC British Columbia","https://www.cbc.ca/webfeed/rss/rss-britishcolumbia","feed"),
("news-cbc-bc-alt","news","Vancouver Sun","https://vancouversun.com/feed","feed"),
("news-tyee","news","The Tyee","https://thetyee.ca/rss/","feed"),
("news-ap","news","PBS NewsHour","https://www.pbs.org/newshour/feed","feed"),
("news-ap-alt","news","NBC News","https://feeds.nbcnews.com/nbcnews/public/news","feed"),
# gov-data replacements (3)
("govdata-ckan-us","gov-data","data.gov CKAN Package List","https://catalog.data.gov/api/3/action/package_list","json_api"),
("govdata-toronto","gov-data","Toronto Open Data Packages","https://ckan0.cf.opendata.inter.prod-toronto.ca/api/3/action/package_search?q=transit&rows=5","json_api"),
("govdata-dataeuropa","gov-data","data.europa.eu Datasets","https://data.europa.eu/api/hub/search/datasets?limit=5","json_api"),
("govdata-datagovuk","gov-data","data.gov.uk Packages","https://data.gov.uk/api/3/action/package_search?q=transport&rows=5","json_api"),
# grants replacements (7)
("grants-npq","grants","Nonprofit Quarterly","https://nonprofitquarterly.org/feed/","feed"),
("grants-nserc","grants","NSERC News","https://www.nserc-crsng.gc.ca/_RSS/RSS-Feed_eng.asp","feed"),
("grants-sshrc","grants","SSHRC News","https://www.sshrc-crsh.gc.ca/_RSS/RSS-Feed_eng.asp","feed"),
("grants-cihr","grants","CIHR News","https://cihr-irsc.gc.ca/e/45378.html","text"),
("grants-candid-blog","grants","Candid Blog","https://blog.candid.org/","text"),
("grants-pnd","grants","Philanthropy News Digest","https://philanthropynewsdigest.org/news","text"),
("grants-devex","grants","Devex","https://www.devex.com/news","text"),
("grants-charityvillage","grants","CharityVillage News","https://charityvillage.com/rss","feed"),
("grants-philanthropist","grants","The Philanthropist","https://thephilanthropist.ca/feed/","feed"),
# real-estate replacements (5)
("re-calculatedrisk","real-estate","Calculated Risk","https://www.calculatedriskblog.com/feeds/posts/default","feed"),
("re-eyeonhousing","real-estate","Eye On Housing","https://eyeonhousing.org/feed/","feed"),
("re-strongtowns","real-estate","Strong Towns Journal","https://www.strongtowns.org/journal/feed","feed"),
("re-cmhc","real-estate","CMHC Newsroom","https://www.cmhc-schl.gc.ca/en/media-newsroom/news-releases.rss","feed"),
("re-nar","real-estate","NAR Realtor Magazine","https://www.nar.realtor/rss","feed"),
("re-toronto-star-housing","real-estate","Toronto Star Housing","https://www.thestar.com/content/thestar/feed.RSSManagerServlet.articles.realestate.xml","feed"),
# marketplace replacements (5)
("mkt-gcsurplus","marketplace","GCSurplus","https://www.gcsurplus.ca/mn-eng.cfm","text"),
("mkt-bcauction","marketplace","BC Auction","https://www.bcauction.ca/","text"),
("mkt-couponfollow","marketplace","CouponFollow","https://www.couponfollow.com/rss","feed"),
("mkt-gizmodo-deals","marketplace","Gizmodo Deals","https://gizmodo.com/rss","feed"),
("mkt-bradsdeals","marketplace","Brads Deals Blog","https://www.bradsdeals.com/blog/feed","feed"),
("mkt-dealcatcher","marketplace","DealCatcher","https://www.dealcatcher.com/rss","feed"),
# events replacements (3)
("evt-cultch","events","The Cultch","https://thecultch.com/feed/","feed"),
("evt-balletbc","events","Ballet BC","https://balletbc.com/feed/","feed"),
("evt-vso","events","Vancouver Symphony","https://www.vancouversymphony.ca/feed/","feed"),
("evt-nvcl","events","North Van City Library","https://www.nvcl.ca/feed","feed"),
# transit replacements (5)
("trn-translink-news","transit","TransLink News","https://www.translink.ca/feed","feed"),
("trn-transportpolitic","transit","The Transport Politic","https://www.thetransportpolitic.com/feed/","feed"),
("trn-metro-mag","transit","Metro Magazine","https://www.metro-magazine.com/rss/","feed"),
("trn-masstransit","transit","Mass Transit Mag","https://www.masstransitmag.com/rss","feed"),
("trn-railwayage","transit","Railway Age","https://www.railwayage.com/rss/","feed"),
("trn-bcferries","transit","BC Ferries","https://www.bcferries.com/","text"),
# weather replacements (6) — all Open-Meteo, pattern already verified
("wx-om-ottawa","weather","Open-Meteo Ottawa","https://api.open-meteo.com/v1/forecast?latitude=45.42&longitude=-75.70&current=temperature_2m,weather_code&timezone=America%2FToronto","json_api"),
("wx-om-halifax","weather","Open-Meteo Halifax","https://api.open-meteo.com/v1/forecast?latitude=44.65&longitude=-63.57&current=temperature_2m,weather_code&timezone=America%2FHalifax","json_api"),
("wx-om-edmonton","weather","Open-Meteo Edmonton","https://api.open-meteo.com/v1/forecast?latitude=53.55&longitude=-113.49&current=temperature_2m,weather_code&timezone=America%2FEdmonton","json_api"),
("wx-om-winnipeg","weather","Open-Meteo Winnipeg","https://api.open-meteo.com/v1/forecast?latitude=49.90&longitude=-97.14&current=temperature_2m,weather_code&timezone=America%2FWinnipeg","json_api"),
("wx-om-quebec","weather","Open-Meteo Quebec City","https://api.open-meteo.com/v1/forecast?latitude=46.81&longitude=-71.21&current=temperature_2m,weather_code&timezone=America%2FToronto","json_api"),
("wx-om-whitehorse","weather","Open-Meteo Whitehorse","https://api.open-meteo.com/v1/forecast?latitude=60.72&longitude=-135.06&current=temperature_2m,weather_code&timezone=America%2FWhitehorse","json_api"),
# legal replacements (3)
("leg-slaw","legal","Slaw Legal Blog","https://www.slaw.ca/feed/","feed"),
("leg-justsecurity","legal","Just Security","https://www.justsecurity.org/feed/","feed"),
("leg-cippic","legal","CIPPIC","https://cippic.ca/en/news/feed","feed"),
("leg-emptywheel","legal","emptywheel","https://www.emptywheel.net/feed/","feed"),
# jobs replacements (6)
("job-remoteok","jobs","RemoteOK","https://remoteok.com/remote-jobs.rss","feed"),
("job-flexjobs","jobs","FlexJobs Articles","https://www.flexjobs.com/blog/feed/","feed"),
("job-jobspresso","jobs","Jobspresso","https://jobspresso.co/feed/","feed"),
("job-smashing","jobs","Smashing Jobs","https://www.smashingmagazine.com/jobs/feed/","feed"),
("job-dailyremote","jobs","DailyRemote","https://dailyremote.com/remote-jobs.rss","feed"),
("job-eluta","jobs","Eluta","https://www.eluta.ca/rss","feed"),
("job-startupjobs","jobs","Startup Jobs (HN)","https://hnrss.org/jobs","feed"),
# community replacements (4)
("com-reddit-van-old","community","r/vancouver (old)","https://old.reddit.com/r/vancouver/.rss","feed"),
("com-citynews","community","CityNews Vancouver","https://www.citynews1130.com/feed/","feed"),
("com-newwestrecord","community","New West Record","https://www.newwestrecord.ca/feed/","feed"),
("com-dailyhive","community","Daily Hive","https://dailyhive.com/feed","feed"),
]

if __name__ == "__main__":
    base = os.path.expanduser("~/workspace/krampus-express/tools")
    out = [{"id": i, "category": c, "name": n, "url": u, "parser": p} for (i, c, n, u, p) in V2]
    json.dump(out, open(f"{base}/sources-v2-candidates.json", "w"), indent=1)
    print(f"{len(out)} v2 candidates")
