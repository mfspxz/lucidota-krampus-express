//! SourceSpec: declarative definition of one scraper.
//!
//! A scraper is data, not code: an id, a category, a URL, and a parser kind.
//! This keeps the 144-scraper fleet auditable as a table rather than a
//! pile of one-off scripts.

use serde::{Deserialize, Serialize};

/// How a fetched body is turned into items.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParserKind {
    /// RSS 2.0 / Atom / RDF feeds, parsed by feed-rs.
    Feed,
    /// JSON API responses (array of objects or {items:[...]}).
    JsonApi,
    /// HTML pages with a fixed list of (selector, fields) rules.
    HtmlList,
    /// Plain-text / CSV-ish sources.
    Text,
    /// XML sitemaps (sitemap.xml / sitemap index). Each <loc> becomes an
    /// item; sitemap-index <loc> entries are included with extra.is_sitemap=true.
    Sitemap,
}

impl ParserKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ParserKind::Feed => "feed",
            ParserKind::JsonApi => "json_api",
            ParserKind::HtmlList => "html_list",
            ParserKind::Text => "text",
            ParserKind::Sitemap => "sitemap",
        }
    }
}

/// What grants us permission to fetch. Two bases, no middle ground:
///
/// - `Web`: ordinary web scraping. robots.txt governs absolutely; a
///   Disallow is never overridden.
/// - `PublicApi`: the provider publishes this endpoint FOR programmatic use
///   under documented terms (free API, open-data licence, etc.). The
///   provider's API terms are the governing permission — a `Disallow: /`
///   aimed at search indexers does not revoke a published API offer.
///   Rate limits, backoff, body caps, and honest UA still apply; only the
///   robots.txt gate is lifted. The terms URL is recorded on every receipt
///   so the basis is auditable. Only for endpoints with explicit
///   programmatic-use terms — never for HTML scraping.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccessBasis {
    Web,
    PublicApi { terms_url: String },
}

impl Default for AccessBasis {
    fn default() -> Self {
        AccessBasis::Web
    }
}

impl AccessBasis {
    pub fn label(&self) -> String {
        match self {
            AccessBasis::Web => "web".to_string(),
            AccessBasis::PublicApi { terms_url } => format!("public_api:{terms_url}"),
        }
    }
}

/// One scraper definition.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceSpec {
    /// Stable id, e.g. "news-cbc-01".
    pub id: String,
    /// Category batch, e.g. "news".
    pub category: String,
    /// Human name.
    pub name: String,
    /// URL to fetch.
    pub url: String,
    pub parser: ParserKind,
    /// Optional CSS selectors for HtmlList parsers: (item, title, link).
    #[serde(default)]
    pub selectors: Vec<String>,
    /// Optional JSON field paths for JsonApi parsers, e.g. ["title","link"].
    #[serde(default)]
    pub fields: Vec<String>,
    /// Per-scraper crawl delay override in seconds (0 = use global).
    #[serde(default)]
    pub crawl_delay_secs: u64,
    /// Whether this scraper is enabled (health monitor can disable).
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Permission basis for fetching. Defaults to Web (robots.txt governs).
    #[serde(default)]
    pub access: AccessBasis,
}

fn default_true() -> bool {
    true
}

impl SourceSpec {
    pub fn new(
        id: &str,
        category: &str,
        name: &str,
        url: &str,
        parser: ParserKind,
    ) -> Self {
        SourceSpec {
            id: id.to_string(),
            category: category.to_string(),
            name: name.to_string(),
            url: url.to_string(),
            parser,
            selectors: Vec::new(),
            fields: Vec::new(),
            crawl_delay_secs: 0,
            enabled: true,
            access: AccessBasis::default(),
        }
    }

    pub fn with_selectors(mut self, selectors: &[&str]) -> Self {
        self.selectors = selectors.iter().map(|s| s.to_string()).collect();
        self
    }

    pub fn with_fields(mut self, fields: &[&str]) -> Self {
        self.fields = fields.iter().map(|s| s.to_string()).collect();
        self
    }
}
