//! KrampusClient: fetch with a receipt per fetch.
//!
//! Throttle is a knob, default AGGRESSIVE (his order 2026-10-08):
//! no robots.txt fetch, no crawl-delay, no 2s floor in the default mode.
//! 429/503 backoff stays (ban math needs the signal), and the BanMath
//! AIMD controller measures the real per-host rate instead of guessing.
//! Sneak mode swaps the plain client for rotating-UA cookie-jar sessions
//! with Cloudflare-challenge retry (his cloudscraper design, ported).

use crate::banmath::BanMath;
use crate::item::{parse_feed, parse_html_list, parse_json_api, parse_sitemap, Item};
use crate::politeness::{Politeness, RobotsDecision, ThrottleConfig};
use crate::receipt::Receipt;
use crate::sneak::{is_challenge_page, SneakSession};
use crate::source::{AccessBasis, ParserKind, SourceSpec};
use crate::{FRAMEWORK_VERSION, USER_AGENT};
use chrono::Utc;
use std::io::Read;
use std::sync::{Arc, RwLock};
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
    /// ETag from the response, if the server sent one (provenance).
    pub etag: Option<String>,
    /// Last-Modified from the response, if the server sent one (provenance).
    pub last_modified: Option<String>,
}

thread_local! {
    /// One sneak session per worker thread (SneakSession is !Sync).
    static SNEAK: std::cell::RefCell<Option<SneakSession>> = std::cell::RefCell::new(None);
}

pub struct KrampusClient {
    http: reqwest::blocking::Client,
    throttle: Arc<Politeness>,
    // RwLock: suggested_delay (read) dominates; reads parallelize across
    // workers instead of serializing on a Mutex. (RT-A2-005)
    ban_math: Arc<RwLock<BanMath>>,
    sneak: bool,
}

fn build_http(user_agent: &str) -> Result<reqwest::blocking::Client, reqwest::Error> {
    // Honor the sandbox egress proxy like curl/python do: reqwest is built
    // with default-features=false (no implicit env-proxy pickup), so we
    // wire HTTP(S)_PROXY explicitly via the shared helper.
    let builder = reqwest::blocking::Client::builder()
        .user_agent(user_agent)
        .timeout(Duration::from_secs(25))
        .connect_timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::limited(5));
    crate::with_egress_proxy(builder).build()
}

impl KrampusClient {
    /// Default = aggressive throttle (his order), ban math on, sneak off.
    /// Throttle mode honors KRAMPUS_THROTTLE / KRAMPUS_MIN_DELAY_MS env.
    pub fn new() -> Result<Self, reqwest::Error> {
        Self::with_throttle(ThrottleConfig::from_env())
    }

    pub fn with_throttle(config: ThrottleConfig) -> Result<Self, reqwest::Error> {
        Ok(KrampusClient {
            http: build_http(USER_AGENT)?,
            throttle: Arc::new(Politeness::with_config(config)),
            ban_math: Arc::new(RwLock::new(BanMath::new())),
            sneak: false,
        })
    }

    /// Enable sneak-thru sessions (rotating UA + cookie jar + challenge retry).
    /// His cloudscraper design, ported: `cloudscraper.create_scraper()`.
    pub fn sneak(mut self) -> Self {
        self.sneak = true;
        self
    }

    pub fn throttle(&self) -> Arc<Politeness> {
        Arc::clone(&self.throttle)
    }

    /// Back-compat alias.
    pub fn politeness(&self) -> Arc<Politeness> {
        self.throttle()
    }

    pub fn ban_math(&self) -> Arc<RwLock<BanMath>> {
        Arc::clone(&self.ban_math)
    }

    /// Fetch robots.txt for the URL's host if due, then return the decision.
    /// Skipped entirely in aggressive mode (fetching then ignoring is theater).
    fn ensure_robots(&self, url: &str) -> RobotsDecision {
        if !self.throttle.config.fetch_robots {
            return RobotsDecision::UnknownAllow;
        }
        let host = match url::Url::parse(url).ok().and_then(|u| u.host_str().map(str::to_string)) {
            Some(h) => h.to_ascii_lowercase(),
            None => return RobotsDecision::UnknownAllow,
        };
        if !self.throttle.needs_robots_refresh(&host) {
            let (d, _) = self.throttle.check(url);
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
                self.throttle.set_robots(&host, &body);
            }
            _ => self.throttle.robots_fetch_failed(&host),
        }
        let (d, _) = self.throttle.check(url);
        d
    }

    /// Fetch one source end-to-end: throttle gate, HTTP, parse, receipt.
    ///
    /// Access basis: `Web` sources go through the throttle gate. In
    /// Standard/Polite modes a Disallow blocks; in Aggressive mode it is
    /// recorded on the receipt (robots_ok=false) but does not block.
    /// `PublicApi` sources skip the robots gate — the provider's published
    /// API terms are the governing permission — but keep rate control.
    pub fn fetch(&self, spec: &SourceSpec) -> FetchResult {
        let started = Instant::now();
        let fetched_at = Utc::now();
        let basis_label = spec.access.label();

        let (robots, allowed) = match &spec.access {
            AccessBasis::PublicApi { .. } => (RobotsDecision::Allowed, true),
            AccessBasis::Web => {
                let robots = self.ensure_robots(&spec.url);
                let (decision, throttle_wait) = self.throttle.check(&spec.url);
                let ban_wait = self
                    .ban_math
                    .read()
                    .expect("banmath lock")
                    .suggested_delay(&spec.url);
                let allowed = matches!(decision, RobotsDecision::Allowed | RobotsDecision::UnknownAllow)
                    && (robots != RobotsDecision::Disallowed
                        || !self.throttle.config.respect_robots);
                let wait = throttle_wait.max(ban_wait);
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
                etag: None,
                last_modified: None,
            };
        }
        self.throttle.mark_request(&spec.url);

        // Retry on TRANSPORT failures only (no HTTP response received).
        // HTTP error statuses are server answers — ban math owns those,
        // retrying them would hammer a struggling server and poison the
        // rate signal. Backoff: 1s, 2s between attempts.
        let (status, body, err, etag, last_modified, attempts) = {
            let mut attempts = 0u32;
            let mut last = (None, Vec::new(), None, None, None);
            for attempt in 0..3u32 {
                attempts = attempt + 1;
                let res = self.get_body(&spec.url);
                // Got an HTTP response (any status) or a non-transport outcome: stop.
                let transport_failed = res.0.is_none();
                last = res;
                if !transport_failed {
                    break;
                }
                if attempt < 2 {
                    std::thread::sleep(Duration::from_secs(1 << attempt));
                }
            }
            (last.0, last.1, last.2, last.3, last.4, attempts)
        };
        let challenged = matches!(status, Some(403) | Some(503)) && is_challenge_page(&body);
        if let Some(s) = status {
            self.throttle.mark_response(&spec.url, s);
            self.ban_math.write().expect("banmath lock").observe_status(
                &spec.url,
                s,
                challenged,
            );
        }
        let items = match (&err, status) {
            (None, Some(s)) if (200..300).contains(&s) => self.parse(spec, &body),
            _ => Vec::new(),
        };
        // Honest bookkeeping: robots_ok=false means robots said no and we
        // fetched anyway (aggressive mode). No theater.
        let robots_ok = robots != RobotsDecision::Disallowed;
        let mut receipt = Receipt::new(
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
        receipt.set_attempts(attempts);
        FetchResult {
            receipt,
            items,
            etag,
            last_modified,
        }
    }

    /// GET with a hard body cap. Returns (status, body, error, etag, last_modified).
    /// Sneak mode: rotating-UA cookie-jar session with challenge retry.
    fn get_body(
        &self,
        url: &str,
    ) -> (
        Option<u16>,
        Vec<u8>,
        Option<FetchError>,
        Option<String>,
        Option<String>,
    ) {
        if self.sneak {
            return SNEAK.with(|cell| {
                let mut slot = cell.borrow_mut();
                let session = slot.get_or_insert_with(|| {
                    SneakSession::new().expect("sneak session builds")
                });
                let (status, mut body, challenged, etag, last_modified) = session.get(url);
                if body.len() > MAX_BODY_BYTES {
                    body.truncate(MAX_BODY_BYTES);
                }
                let err = if challenged {
                    Some(FetchError::Io("cloudflare challenge on all attempts".to_string()))
                } else if status.is_none() {
                    Some(FetchError::Io("sneak session: all attempts failed".to_string()))
                } else {
                    None
                };
                (status, body, err, etag, last_modified)
            });
        }
        let resp = match self.http.get(url).send() {
            Ok(r) => r,
            Err(e) => return (None, Vec::new(), Some(FetchError::Http(e)), None, None),
        };
        let status = resp.status().as_u16();
        let etag = resp
            .headers()
            .get(reqwest::header::ETAG)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let last_modified = resp
            .headers()
            .get(reqwest::header::LAST_MODIFIED)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let mut body = Vec::with_capacity(64 * 1024);
        let mut limited = resp.take((MAX_BODY_BYTES + 1) as u64);
        match limited.read_to_end(&mut body) {
            Ok(_) => {}
            Err(e) => {
                return (
                    Some(status),
                    body,
                    Some(FetchError::Io(e.to_string())),
                    etag,
                    last_modified,
                )
            }
        }
        if body.len() > MAX_BODY_BYTES {
            body.truncate(MAX_BODY_BYTES);
        }
        (Some(status), body, None, etag, last_modified)
    }

    /// Dispatch to the right pure parser. No network, no clock.
    fn parse(&self, spec: &SourceSpec, body: &[u8]) -> Vec<Item> {
        match spec.parser {
            ParserKind::Feed => parse_feed(&spec.id, body),
            ParserKind::JsonApi => parse_json_api(&spec.id, body, &spec.fields),
            ParserKind::HtmlList => parse_html_list(&spec.id, body, &spec.selectors),
            ParserKind::Text => parse_text(&spec.id, body),
            ParserKind::Sitemap => parse_sitemap(&spec.id, body),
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

    #[test]
    fn default_client_is_aggressive() {
        std::env::remove_var("KRAMPUS_THROTTLE");
        let c = KrampusClient::new().expect("builds");
        assert_eq!(c.throttle.config.mode, crate::politeness::ThrottleMode::Aggressive);
        assert!(!c.throttle.config.fetch_robots);
    }

    #[test]
    fn sneak_builder_enables_sneak() {
        let c = KrampusClient::new().expect("builds").sneak();
        assert!(c.sneak);
    }

    #[test]
    fn with_throttle_polite_restores_old_behavior() {
        let c =
            KrampusClient::with_throttle(ThrottleConfig::polite()).expect("builds");
        assert!(c.throttle.config.fetch_robots);
        assert!(c.throttle.config.respect_robots);
    }
}
