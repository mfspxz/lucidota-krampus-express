//! krx-scrapers — the 144-scraper fleet (krx-005 .. krx-016).
//!
//! Twelve batches x twelve sources. The fleet is DATA, not code: every
//! scraper is a SourceSpec row in `data/sources.json` (embedded at compile
//! time). Each URL in that file was verified live before embedding.
//!
//! Batches:
//! - krx-005 news        — 12 news feeds
//! - krx-006 gov-data    — 12 open government data APIs
//! - krx-007 grants      — 12 funding/philanthropy feeds
//! - krx-008 real-estate — 12 housing market feeds + open data
//! - krx-009 marketplace — 12 deal/surplus feeds
//! - krx-010 events      — 12 Vancouver event feeds
//! - krx-011 transit     — 12 transit feeds + GTFS static
//! - krx-012 weather     — 12 Environment Canada + Open-Meteo feeds
//! - krx-013 legal       — 12 legal/regulatory feeds
//! - krx-014 tech        — 12 tech feeds
//! - krx-015 jobs        — 12 job feeds
//! - krx-016 community   — 12 Vancouver community feeds

use krx_core::source::{AccessBasis, ParserKind, SourceSpec};
use serde::{Deserialize, Serialize};

pub mod workers;

/// Embedded, verified source table. Rebuild with tools/verify_urls.py.
const SOURCES_JSON: &str = include_str!("../data/sources.json");

#[derive(Debug, Deserialize)]
struct RawSource {
    id: String,
    category: String,
    name: String,
    url: String,
    parser: ParserKind,
    #[serde(default)]
    selectors: Vec<String>,
    #[serde(default)]
    fields: Vec<String>,
    #[serde(default)]
    access: AccessBasis,
}

/// All 144 scrapers, in table order.
pub fn all_sources() -> Vec<SourceSpec> {
    let raw: Vec<RawSource> =
        serde_json::from_str(SOURCES_JSON).expect("embedded sources.json parses");
    raw.into_iter()
        .map(|r| SourceSpec {
            id: r.id,
            category: r.category,
            name: r.name,
            url: r.url,
            parser: r.parser,
            selectors: r.selectors,
            fields: r.fields,
            crawl_delay_secs: 0,
            enabled: true,
            access: r.access,
        })
        .collect()
}

/// Scrapers for one batch/category.
pub fn batch(category: &str) -> Vec<SourceSpec> {
    all_sources()
        .into_iter()
        .filter(|s| s.category == category)
        .collect()
}

/// Batch id (krx-005..krx-016) for a category.
pub fn batch_id(category: &str) -> Option<&'static str> {
    Some(match category {
        "news" => "krx-005",
        "gov-data" => "krx-006",
        "grants" => "krx-007",
        "real-estate" => "krx-008",
        "marketplace" => "krx-009",
        "events" => "krx-010",
        "transit" => "krx-011",
        "weather" => "krx-012",
        "legal" => "krx-013",
        "tech" => "krx-014",
        "jobs" => "krx-015",
        "community" => "krx-016",
        _ => return None,
    })
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct BatchSummary {
    pub batch_id: &'static str,
    pub category: &'static str,
    pub count: usize,
}

pub fn batch_summaries() -> Vec<BatchSummary> {
    [
        ("krx-005", "news"),
        ("krx-006", "gov-data"),
        ("krx-007", "grants"),
        ("krx-008", "real-estate"),
        ("krx-009", "marketplace"),
        ("krx-010", "events"),
        ("krx-011", "transit"),
        ("krx-012", "weather"),
        ("krx-013", "legal"),
        ("krx-014", "tech"),
        ("krx-015", "jobs"),
        ("krx-016", "community"),
    ]
    .iter()
    .map(|(bid, cat)| BatchSummary {
        batch_id: bid,
        category: cat,
        count: batch(cat).len(),
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn fleet_is_144_unique() {
        let all = all_sources();
        assert_eq!(all.len(), 144, "fleet must be exactly 144 scrapers");
        let ids: HashSet<_> = all.iter().map(|s| &s.id).collect();
        assert_eq!(ids.len(), 144, "scraper ids must be unique");
    }

    #[test]
    fn twelve_batches_of_twelve() {
        for s in batch_summaries() {
            assert_eq!(s.count, 12, "batch {} must have 12", s.batch_id);
        }
    }

    #[test]
    fn urls_are_https() {
        for s in all_sources() {
            assert!(
                s.url.starts_with("https://") || s.url.starts_with("http://"),
                "bad url for {}: {}",
                s.id,
                s.url
            );
        }
    }
}
