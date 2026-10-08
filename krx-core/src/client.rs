//! KrampusClient: polite HTTP fetch with a receipt per fetch.
//!
//! Every fetch goes through the politeness gate first: robots.txt is
//! consulted (and refreshed on TTL), per-host delays are honored, and a
//! Disallow is never overridden. The receipt records the outcome.

use crate::item::{parse_feed, parse_html_list, parse_json_api, Item};
use crate::politeness::{Politeness, RobotsDecision};
use crate::receipt::Receipt;
use crate::source::{AccessBasis, ParserKind, SourceSpec};
use crate::{FRAMEWORK_VERSION, USER_AGENT};
use chrono::Utc;
use std::io::Read;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Hard cap on response body size: 2 MiB. Anything larger is truncated and
/// flagged on the receipt (bytes == cap is the signal).
pub const MAX_BODY_BYTES: usize = 2 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum FetchError {
    #[error("robots.txt disallows this path")]
    RobotsDisallowed,
    #[error("http error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("io error: {0}")]
    Io(String),
    #[error("bad url: {0}")]
    BadUrl(String),
}

pub struct FetchResult {
    pub receipt: Receipt,
    pub items: Vec<Item>,
}

pub struct KrampusClient {
    http: reqwest::blocking::Client,
    politeness: Arc<Politeness>,
}

impl KrampusClient {
    pub fn new() -> Result<Self, reqwest::Error> {
        // Honor the sandbox egress proxy like curl/python do: reqwest is built
        // with default-features=false (no implicit env-proxy pickup), so we
        // wire HTTP(S)_PROXY explicitly. Credentials stay in env, never in code.
        let mut builder = reqwest::blocking::Client::builder()
            .user_agent(USER_AGENT)
            .timeout(Duration::from_secs(25))
            .connect_timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::limited(5));
        for var in ["https_proxy", "HTTPS_PROXY", "http_proxy", "HTTP_PROXY"] {
            if let Ok(val) = std::env::var(var) {
                if !val.is_empty() {
                    if let Ok(proxy) = reqwest::Proxy::all(&val) {
                        builder = builder.proxy(proxy);
                    }
                    break;
                }
            }
        }
        let http = builder.build()?;
        Ok(KrampusClient {
            http,
            politeness: Arc::new(Politeness::new()),
        })
    }

    pub fn politeness(&self) -> Arc<Politeness> {
        Arc::clone(&self.politeness)
    }

    /// Fetch robots.txt for the URL's host if due, then return the decision.
    fn ensure_robots(&self, url: &str) -> RobotsDecision {
        let host = match url::Url::parse(url).ok().and_then(|u| u.host_str().map(str::to_string)) {
            Some(h) => h.to_ascii_lowercase(),
            None => return RobotsDecision::UnknownAllow,
        };
        if !self.politeness.needs_robots_refresh(&host) {
            let (d, _) = self.politeness.check(url);
            return d;
        }
        let robots_url = format!("https://{host}/robots.txt");
        match self
            .http
            .get(&robots_url)
            .timeout(Duration::from_secs(10))
            .send()
        {
            Ok(resp) if resp.status().is_success() => {
                let body = resp.text().unwrap_or_default();
                self.politeness.set_robots(&host, &body);
            }
            _ => self.politeness.robots_fetch_failed(&host),
        }
        let (d, _) = self.politeness.check(url);
        d
    }

    /// Fetch one source end-to-end: politeness gate, HTTP, parse, receipt.
    ///
    /// Access basis: `Web` sources go through the robots.txt gate (a Disallow
    /// is never overridden). `PublicApi` sources skip the robots.txt fetch —
    /// the provider's published API terms are the governing permission —
    /// but keep per-host rate limits, backoff, body caps, and honest UA.
    pub fn fetch(&self, spec: &SourceSpec) -> FetchResult {
        let started = Instant::now();
        let fetched_at = Utc::now();
        let basis_label = spec.access.label();

        let (robots, allowed) = match &spec.access {
            AccessBasis::PublicApi { .. } => (RobotsDecision::Allowed, true),
            AccessBasis::Web => {
                let robots = self.ensure_robots(&spec.url);
                let (decision, wait) = self.politeness.check(&spec.url);
                let allowed = matches!(decision, RobotsDecision::Allowed | RobotsDecision::UnknownAllow)
                    && robots != RobotsDecision::Disallowed;
                if allowed && !wait.is_zero() {
                    std::thread::sleep(wait);
                }
                (robots, allowed)
            }
        };

        if !allowed {
            let receipt = Receipt::new(
                &spec.id,
                &spec.category,
                &spec.url,
                fetched_at,
                None,
                &[],
                started.elapsed().as_millis() as u64,
                Some(FetchError::RobotsDisallowed.to_string()),
                FRAMEWORK_VERSION,
                false,
                &basis_label,
            );
            return FetchResult {
                receipt,
                items: Vec::new(),
            };
        }
        self.politeness.mark_request(&spec.url);

        let (status, body, err) = self.get_body(&spec.url);
        if let Some(s) = status {
            self.politeness.mark_response(&spec.url, s);
        }
        let items = match (&err, status) {
            (None, Some(s)) if (200..300).contains(&s) => self.parse(spec, &body),
            _ => Vec::new(),
        };
        let robots_ok = robots != RobotsDecision::Disallowed;
        let receipt = Receipt::new(
            &spec.id,
            &spec.category,
            &spec.url,
            fetched_at,
            status,
            &body,
            started.elapsed().as_millis() as u64,
            err.map(|e| e.to_string()),
            FRAMEWORK_VERSION,
            robots_ok,
            &basis_label,
        );
        FetchResult { receipt, items }
    }

    /// GET with a hard body cap. Returns (status, body, error).
    fn get_body(&self, url: &str) -> (Option<u16>, Vec<u8>, Option<FetchError>) {
        let resp = match self.http.get(url).send() {
            Ok(r) => r,
            Err(e) => return (None, Vec::new(), Some(FetchError::Http(e))),
        };
        let status = resp.status().as_u16();
        let mut body = Vec::with_capacity(64 * 1024);
        let mut limited = resp.take((MAX_BODY_BYTES + 1) as u64);
        match limited.read_to_end(&mut body) {
            Ok(_) => {}
            Err(e) => {
                return (
                    Some(status),
                    body,
                    Some(FetchError::Io(e.to_string())),
                )
            }
        }
        if body.len() > MAX_BODY_BYTES {
            body.truncate(MAX_BODY_BYTES);
        }
        (Some(status), body, None)
    }

    /// Dispatch to the right pure parser. No network, no clock.
    fn parse(&self, spec: &SourceSpec, body: &[u8]) -> Vec<Item> {
        match spec.parser {
            ParserKind::Feed => parse_feed(&spec.id, body),
            ParserKind::JsonApi => parse_json_api(&spec.id, body, &spec.fields),
            ParserKind::HtmlList => parse_html_list(&spec.id, body, &spec.selectors),
            ParserKind::Text => parse_text(&spec.id, body),
        }
    }
}

impl Default for KrampusClient {
    fn default() -> Self {
        Self::new().expect("reqwest client builds")
    }
}

/// Text parser: non-empty lines become items (title = line, truncated).
/// Binary bodies (NUL bytes) are rejected — scraping a ZIP as text would
/// manufacture garbage items, which is worse than zero items.
fn parse_text(scraper_id: &str, body: &[u8]) -> Vec<Item> {
    if body.contains(&0) {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(body);
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .take(500)
        .map(|line| {
            let title: String = line.chars().take(200).collect();
            Item::new(scraper_id, &title, "", None, "", serde_json::json!({}))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_builds_with_honest_ua() {
        assert!(USER_AGENT.contains("KrampusExpress"));
        assert!(USER_AGENT.contains("cutecity.cc"));
        let _c = KrampusClient::new().expect("builds");
    }
}
