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
    let kept: Vec<(String, String)> = u
        .query_pairs()
        .filter(|(k, _)| !drop_params.contains(&k.as_ref()))
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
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
/// `{"data":[{...}]}`. Field paths from spec (title,url,date,summary)
/// default to common key names.
pub fn parse_json_api(scraper_id: &str, body: &[u8], fields: &[String]) -> Vec<Item> {
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(body) else {
        return Vec::new();
    };
    let arr = if let Some(a) = v.as_array() {
        a.clone()
    } else {
        ["items", "results", "data", "entries"]
            .iter()
            .find_map(|k| v.get(*k).and_then(|x| x.as_array()).cloned())
            .unwrap_or_default()
    };
    let title_keys = field_or(fields, 0, &["title", "name", "headline"]);
    let url_keys = field_or(fields, 1, &["url", "link", "permalink", "href"]);
    let date_keys = field_or(fields, 2, &["published_at", "date", "published", "created_at", "updated"]);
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
        .collect()
}

fn field_or(fields: &[String], idx: usize, defaults: &[&str]) -> Vec<String> {
    if idx < fields.len() && !fields[idx].is_empty() {
        fields[idx].split(',').map(|s| s.trim().to_string()).collect()
    } else {
        defaults.iter().map(|s| s.to_string()).collect()
    }
}

fn first_str(o: &serde_json::Map<String, serde_json::Value>, keys: &[String]) -> String {
    keys.iter()
        .find_map(|k| o.get(k))
        .and_then(|v| match v {
            serde_json::Value::String(s) => Some(s.clone()),
            serde_json::Value::Number(n) => Some(n.to_string()),
            _ => None,
        })
        .unwrap_or_default()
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
}
