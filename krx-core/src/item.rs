//! Item: the normalized unit of extracted data.
//!
//! Every parser — feed, JSON API, HTML list, text — produces the same Item
//! shape. Extraction is a pure function of (url, body, content-type):
//! no network, no clock, no randomness. The item id is the blake2b-256 of
//! the canonical payload (title, url, summary — NOT scraper_id), so the same
//! content fetched by two different scrapers collapses to one id. Attribution
//! to the fetching scraper lives in the field and in Provenance, not in the id.

use crate::receipt::content_hash;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Item {
    /// blake2b-256 of canonical (scraper_id, url, title, body) — content address.
    pub id: String,
    pub scraper_id: String,
    pub title: String,
    pub url: String,
    pub published_at: Option<DateTime<Utc>>,
    pub summary: String,
    /// Extra parser-specific fields, kept verbatim.
    pub extra: serde_json::Value,
}

impl Item {
    pub fn new(
        scraper_id: &str,
        title: &str,
        url: &str,
        published_at: Option<DateTime<Utc>>,
        summary: &str,
        extra: serde_json::Value,
    ) -> Self {
        let canonical = serde_json::json!({
            "url": normalize_url(url),
            "title": title.trim(),
            "summary": summary.trim(),
        });
        Item {
            id: content_hash(canonical.to_string().as_bytes()),
            scraper_id: scraper_id.to_string(),
            title: title.trim().to_string(),
            url: normalize_url(url),
            published_at,
            summary: summary.trim().to_string(),
            extra,
        }
    }
}

/// Canonical URL form: lowercase scheme+host, drop default ports, drop
/// trailing slash on bare paths, drop common tracking params.
pub fn normalize_url(raw: &str) -> String {
    let Ok(mut u) = url::Url::parse(raw.trim()) else {
        return raw.trim().to_string();
    };
    u.set_fragment(None);
    if (u.scheme() == "http" && u.port() == Some(80))
        || (u.scheme() == "https" && u.port() == Some(443))
    {
        let _ = u.set_port(None);
    }
    // strip tracking params
    let drop_params = [
        "utm_source", "utm_medium", "utm_campaign", "utm_term", "utm_content", "fbclid",
        "gclid", "msclkid", "mc_cid", "mc_eid",
    ];
    let mut kept: Vec<(String, String)> = u
        .query_pairs()
        .filter(|(k, _)| !drop_params.contains(&k.as_ref()))
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    // Sort for canonical form: ?b=1&a=2 and ?a=2&b=1 must produce the same
    // URL, or dedup is bypassed by param reordering. (RT-A2-006)
    kept.sort();
    u.set_query(None);
    if !kept.is_empty() {
        let q: Vec<String> = kept
            .iter()
            .map(|(k, v)| format!("{}={}", k, v))
            .collect();
        u.set_query(Some(&q.join("&")));
    }
    u.to_string()
}

/// Parse a feed entry (RSS/Atom) into items. Pure function.
pub fn parse_feed(scraper_id: &str, body: &[u8]) -> Vec<Item> {
    let text = String::from_utf8_lossy(body);
    let Ok(feed) = feed_rs::parser::parse(text.as_bytes()) else {
        return Vec::new();
    };
    feed
        .entries
        .iter()
        .map(|e| {
            let title = e
                .title
                .as_ref()
                .map(|t| t.content.clone())
                .unwrap_or_default();
            let link = e
                .links
                .first()
                .map(|l| l.href.clone())
                .unwrap_or_default();
            let published = e.published.or(e.updated);
            let summary = e
                .summary
                .as_ref()
                .map(|s| s.content.clone())
                .or_else(|| e.content.as_ref().and_then(|c| c.body.clone()))
                .unwrap_or_default();
            Item::new(scraper_id, &title, &link, published, &summary, serde_json::json!({}))
        })
        .collect()
}

/// Parse a JSON API body into items. Pure function.
/// Accepts: `[{...}]`, `{"items":[{...}]}`, `{"results":[{...}]}`,
/// `{"data":[{...}]}`, and single objects `{"title":...}` (treated as
/// one item). Field paths from spec (title,url,date,summary) default to
/// common key names; dot-notation (`current.temperature_2m`) reaches into
/// nested objects.
pub fn parse_json_api(scraper_id: &str, body: &[u8], fields: &[String]) -> Vec<Item> {
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(body) else {
        return Vec::new();
    };
    let arr: Vec<serde_json::Value> = if let Some(a) = v.as_array() {
        a.clone()
    } else if let Some(o) = v.as_object() {
        // Try the conventional wrapper keys first.
        let nested = ["items", "results", "data", "entries"]
            .iter()
            .find_map(|k| o.get(*k).and_then(|x| x.as_array()).cloned());
        match nested {
            Some(a) => a,
            // No array: treat a single object with recognizable fields as one item.
            // Guards against turning error payloads ({"error": ...}) into items.
            None if looks_like_item(o) => vec![serde_json::Value::Object(o.clone())],
            None => Vec::new(),
        }
    } else {
        Vec::new()
    };
    let title_keys = field_or(fields, 0, &["title", "name", "headline"]);
    let url_keys = field_or(fields, 1, &["url", "link", "permalink", "href"]);
    let date_keys = field_or(fields, 2, &["published_at", "date", "published", "created_at", "updated", "time"]);
    let summary_keys = field_or(fields, 3, &["summary", "description", "excerpt", "body", "text"]);
    arr.iter()
        .filter_map(|o| o.as_object())
        .map(|o| {
            let title = first_str(o, &title_keys);
            let link = first_str(o, &url_keys);
            let published = first_str(o, &date_keys)
                .parse::<DateTime<Utc>>()
                .ok();
            let summary = first_str(o, &summary_keys);
            Item::new(scraper_id, &title, &link, published, &summary, serde_json::Value::Object(o.clone()))
        })
        // Drop items that are completely empty (no title AND no summary AND no url).
        .filter(|i| !(i.title.is_empty() && i.summary.is_empty() && i.url.is_empty()))
        .collect()
}

/// Heuristic: does this object look like a content item rather than an
/// error/status envelope? Requires at least one recognized content key.
fn looks_like_item(o: &serde_json::Map<String, serde_json::Value>) -> bool {
    const HINTS: &[&str] = &[
        "title", "name", "headline", "url", "link", "summary", "description",
        "current", "temperature", "weather", "price", "content", "text", "body",
    ];
    // Reject obvious error envelopes.
    if o.contains_key("error") || o.contains_key("errors") || o.contains_key("message") && o.len() <= 2 {
        // Allow {"message": ...} only if other content keys exist.
        if !HINTS.iter().any(|h| o.contains_key(*h)) {
            return false;
        }
    }
    HINTS.iter().any(|h| o.contains_key(*h))
}

fn field_or(fields: &[String], idx: usize, defaults: &[&str]) -> Vec<String> {
    if idx < fields.len() && !fields[idx].is_empty() {
        fields[idx].split(',').map(|s| s.trim().to_string()).collect()
    } else {
        defaults.iter().map(|s| s.to_string()).collect()
    }
}

/// First non-empty string value for any of the key PATHS.
/// A path may use dot-notation to descend into nested objects
/// (e.g. "current.temperature_2m"). Numbers/bools stringify.
fn first_str(o: &serde_json::Map<String, serde_json::Value>, keys: &[String]) -> String {
    for p in keys {
        let mut cur: &serde_json::Value = &serde_json::Value::Object(o.clone());
        let mut ok = true;
        for seg in p.split('.') {
            match cur.as_object().and_then(|m| m.get(seg)) {
                Some(v) => cur = v,
                None => {
                    ok = false;
                    break;
                }
            }
        }
        if !ok {
            continue;
        }
        let s = match cur {
            serde_json::Value::String(x) => x.clone(),
            serde_json::Value::Number(n) => n.to_string(),
            serde_json::Value::Bool(b) => b.to_string(),
            _ => continue,
        };
        if !s.trim().is_empty() {
            return s;
        }
    }
    String::new()
}

/// Parse an XML sitemap (urlset or sitemapindex) into items.
/// Each <loc> becomes an item (title = URL, url = URL). Sitemap-index
/// entries get extra.is_sitemap=true so callers can recurse if desired.
/// Pure function, no network. Malformed XML yields empty, never panics.
pub fn parse_sitemap(scraper_id: &str, body: &[u8]) -> Vec<Item> {
    let text = String::from_utf8_lossy(body);
    let is_index = text.contains("<sitemapindex") || text.contains("<sitemap>");
    let mut items = Vec::new();
    // Minimal tag scanner: find <loc>...</loc> pairs. Sitemaps are
    // machine-generated and flat; a full XML parser is overkill and
    // a larger attack surface (entity expansion).
    let mut pos = 0;
    while let Some(start) = text[pos..].find("<loc>") {
        let s = pos + start + 5;
        let Some(end) = text[s..].find("</loc>") else { break };
        let url = text[s..s + end].trim().to_string();
        pos = s + end + 6;
        if url.is_empty() || url.len() > 2048 {
            continue;
        }
        // Basic sanity: must look like a URL, not an injection.
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            continue;
        }
        let extra = if is_index {
            serde_json::json!({"is_sitemap": true})
        } else {
            serde_json::json!({})
        };
        // Title = last path segment, human-readable-ish.
        let title = url
            .rsplit('/')
            .next()
            .unwrap_or(&url)
            .replace(['-', '_'], " ");
        items.push(Item::new(scraper_id, &title, &url, None, "", extra));
        if items.len() >= 5000 {
            break; // bound: hostile sitemaps don't get unbounded items
        }
    }
    items
}

/// Parse an HTML list page with CSS selectors. Pure function.
/// selectors = [item_selector, title_selector, link_selector].
pub fn parse_html_list(scraper_id: &str, body: &[u8], selectors: &[String]) -> Vec<Item> {
    if selectors.len() < 2 {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(body);
    let doc = scraper::Html::parse_document(&text);
    let Ok(item_sel) = scraper::Selector::parse(&selectors[0]) else {
        return Vec::new();
    };
    let title_sel = scraper::Selector::parse(&selectors[1]).ok();
    let link_sel = selectors
        .get(2)
        .and_then(|s| scraper::Selector::parse(s).ok());
    doc.select(&item_sel)
        .map(|el| {
            let title = title_sel
                .as_ref()
                .and_then(|s| el.select(s).next())
                .map(|t| t.text().collect::<String>())
                .unwrap_or_default();
            let link = link_sel
                .as_ref()
                .and_then(|s| el.select(s).next())
                .and_then(|a| a.value().attr("href"))
                .unwrap_or("")
                .to_string();
            Item::new(scraper_id, &title, &link, None, "", serde_json::json!({}))
        })
        .filter(|i| !i.title.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn item_id_deterministic() {
        let a = Item::new("s", "T", "https://x.com/a?utm_source=z", None, "sum", serde_json::json!({}));
        let b = Item::new("s", "T", "https://x.com/a", None, "sum", serde_json::json!({}));
        assert_eq!(a.id, b.id, "tracking params must not change identity");
    }

    #[test]
    fn param_order_does_not_change_identity() {
        // RT-A2-006: ?b=1&a=2 vs ?a=2&b=1 must canonicalize identically,
        // or dedup is bypassed by reordering.
        let a = Item::new("s", "T", "https://x.com/a?b=1&a=2", None, "sum", serde_json::json!({}));
        let b = Item::new("s", "T", "https://x.com/a?a=2&b=1", None, "sum", serde_json::json!({}));
        assert_eq!(a.id, b.id, "param order must not change identity");
        assert_eq!(normalize_url("https://x.com/a?b=1&a=2"), normalize_url("https://x.com/a?a=2&b=1"));
    }

    #[test]
    fn feed_parse_minimal_rss() {
        let rss = br#"<?xml version="1.0"?><rss version="2.0"><channel><title>t</title>
        <item><title>Hello</title><link>https://e.com/1</link><description>world</description></item>
        </channel></rss>"#;
        let items = parse_feed("s", rss);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "Hello");
    }

    #[test]
    fn json_api_parse_array() {
        let body = br#"[{"title":"A","url":"https://e.com/a","summary":"s"}]"#;
        let items = parse_json_api("s", body, &[]);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "A");
    }

    #[test]
    fn json_api_bad_body_empty() {
        assert!(parse_json_api("s", b"not json", &[]).is_empty());
    }

    #[test]
    fn json_api_single_object_becomes_one_item() {
        let body = br#"{"latitude":49.28,"current":{"time":"2026-10-09T12:00","temperature_2m":15.2,"weather_code":3}}"#;
        let fields: Vec<String> = vec![
            "current.temperature_2m".into(),
            "".into(),
            "current.time".into(),
            "current.weather_code".into(),
        ];
        let items = parse_json_api("wx", body, &fields);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "15.2");
        assert_eq!(items[0].summary, "3");
        // full payload preserved in extra
        assert_eq!(items[0].extra["current"]["weather_code"], serde_json::json!(3));
    }

    #[test]
    fn json_api_rejects_error_envelope() {
        // {"error": ...} must NOT become an item
        assert!(parse_json_api("s", br#"{"error":"rate limited"}"#, &[]).is_empty());
        assert!(parse_json_api("s", br#"{"message":"not found"}"#, &[]).is_empty());
    }

    #[test]
    fn json_api_nested_dot_path() {
        let body = br#"{"items": [{"a": {"b": {"c": "deep"}}}]}"#;
        let items = parse_json_api("s", body, &["a.b.c".to_string()]);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "deep");
    }

    #[test]
    fn sitemap_parse_urlset() {
        let xml = br#"<?xml version="1.0" encoding="UTF-8"?>
<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">
<url><loc>https://e.com/page-one</loc><lastmod>2026-01-01</lastmod></url>
<url><loc>https://e.com/page_two</loc></url>
</urlset>"#;
        let items = parse_sitemap("s", xml);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].url, "https://e.com/page-one");
        assert_eq!(items[0].title, "page one");
        assert_eq!(items[1].title, "page two");
    }

    #[test]
    fn sitemap_parse_index_marks_entries() {
        let xml = br#"<?xml version="1.0"?><sitemapindex>
<sitemap><loc>https://e.com/s1.xml</loc></sitemap>
</sitemapindex>"#;
        let items = parse_sitemap("s", xml);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].extra["is_sitemap"], serde_json::json!(true));
    }

    #[test]
    fn sitemap_rejects_non_urls_and_garbage() {
        assert!(parse_sitemap("s", b"not xml at all").is_empty());
        assert!(parse_sitemap("s", b"<loc>javascript:alert(1)</loc>").is_empty());
        assert!(parse_sitemap("s", b"<loc></loc>").is_empty());
    }
}
