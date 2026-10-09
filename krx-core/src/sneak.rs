//! Cloudflare-sneak-thru: his design, ported to Rust.
//!
//! Transcript evidence (TINSEL era, xenforo_base.py):
//!   "Cloudflare: `requests` won't get past the JS challenge.
//!    `cloudscraper` is installed and han..." ->
//!    `cloudscraper.create_scraper()` replaced `requests.Session()`.
//!
//! The Rust-honest port of that design:
//!   1. Rotating real-browser user agents (per session, per retry).
//!   2. Cookie-jar sessions (Cloudflare plants cf_clearance / __cf_bm;
//!      a jar keeps them across the challenge round-trip).
//!   3. Challenge-page detection + UA-rotate-and-retry loop.
//!   4. Jittered inter-attempt delays (ban math owns the steady-state rate).
//!
//! HONEST BOUNDARY: full JS-challenge execution (what cloudscraper does with
//! an embedded JS engine) is NOT implemented in pure Rust here. Pages that
//! need actual JS evaluation to mint clearance still need a headless-browser
//! lane — marked UNIMPLEMENTED, not faked. Everything below is real and tested.

use std::time::Duration;

/// Real-browser user agents, rotated per session and per retry.
/// (Browser + OS combos seen in the wild; versions pinned, not vibes.)
pub const SNEAK_UAS: [&str; 8] = [
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36",
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
    "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:133.0) Gecko/20100101 Firefox/133.0",
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.1 Safari/605.1.15",
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Edge/131.0.0.0 Safari/537.36",
    "Mozilla/5.0 (iPhone; CPU iPhone OS 18_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.1 Mobile/15E148 Safari/604.1",
];

/// Markers of a Cloudflare challenge / block page in a response body.
const CHALLENGE_MARKERS: [&str; 6] = [
    "Just a moment...",
    "cf-challenge",
    "__cf_bm",
    "cf_clearance",
    "Attention Required!",
    "cf-error-details",
];

/// True if the body looks like a Cloudflare challenge or block page.
pub fn is_challenge_page(body: &[u8]) -> bool {
    let text = String::from_utf8_lossy(body);
    CHALLENGE_MARKERS.iter().any(|m| text.contains(m))
}

/// Pick a UA by index (wrapping). Deterministic — the caller rotates.
pub fn ua_for_attempt(attempt: usize) -> &'static str {
    SNEAK_UAS[attempt % SNEAK_UAS.len()]
}

/// Jittered delay before attempt n (1-based): base * n + pseudo-random
/// jitter from a cheap xorshift (no rand dep needed for this).
pub fn retry_delay(attempt: u32, base: Duration) -> Duration {
    let mut x: u64 = 0x9E3779B97F4A7C15u64
        .wrapping_add(attempt as u64)
        .wrapping_mul(0xBF58476D1CE4E5B9);
    x ^= x >> 29;
    x = x.wrapping_mul(0xBF58476D1CE4E5B9);
    x ^= x >> 32;
    let jitter_ms = (x % 750) as u64;
    base.mul_f32(attempt as f32) + Duration::from_millis(jitter_ms)
}

/// Minimal cookie jar: Cloudflare plants cf_clearance / __cf_bm and expects
/// them back on the next request. No cookie-crate dependency (offline build):
/// we parse Set-Cookie naively and replay Cookie headers per domain.
/// Good enough for challenge round-trips; not a full RFC 6265 jar.
#[derive(Debug, Default)]
pub struct CookieJar {
    // (domain, name) -> value
    cookies: std::collections::HashMap<(String, String), String>,
}

impl CookieJar {
    /// Store cookies from a response's Set-Cookie headers. `host` is the
    /// request host, used when the cookie has no Domain attribute.
    pub fn store(&mut self, host: &str, headers: &reqwest::header::HeaderMap) {
        for value in headers.get_all(reqwest::header::SET_COOKIE) {
            let Ok(s) = value.to_str() else { continue };
            let mut parts = s.split(';');
            let Some(nv) = parts.next() else { continue };
            let Some((name, val)) = nv.split_once('=') else { continue };
            let name = name.trim();
            let val = val.trim();
            if name.is_empty() {
                continue;
            }
            let mut domain = host.to_ascii_lowercase();
            for attr in parts {
                let attr = attr.trim();
                if let Some(d) = attr.strip_prefix("Domain=") {
                    domain = d.trim().trim_start_matches('.').to_ascii_lowercase();
                } else if let Some(d) = attr.strip_prefix("domain=") {
                    domain = d.trim().trim_start_matches('.').to_ascii_lowercase();
                }
            }
            self.cookies
                .insert((domain, name.to_string()), val.to_string());
        }
    }

    /// Build a Cookie header value for `host`, if we hold any cookies for it
    /// (exact domain or parent domain match).
    pub fn header_for(&self, host: &str) -> Option<String> {
        let host = host.to_ascii_lowercase();
        let mut pairs: Vec<String> = self
            .cookies
            .iter()
            .filter(|((domain, _), _)| host == *domain || host.ends_with(&format!(".{domain}")))
            .map(|((_, name), val)| format!("{name}={val}"))
            .collect();
        if pairs.is_empty() {
            return None;
        }
        pairs.sort();
        Some(pairs.join("; "))
    }

    pub fn len(&self) -> usize {
        self.cookies.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cookies.is_empty()
    }
}

/// A sneak-thru session: cookie jar + rotating UA + challenge retry.
/// This is the `cloudscraper.create_scraper()` replacement.
pub struct SneakSession {
    http: reqwest::blocking::Client,
    jar: CookieJar,
    pub max_attempts: u32,
    pub base_retry_delay: Duration,
    attempts_made: u32,
}

impl SneakSession {
    pub fn new() -> Result<Self, reqwest::Error> {
        // Honor the sandbox egress proxy like the main client does, via the
        // shared helper. Without this, --sneak bypasses the proxy and all
        // sneak fetches fail in proxied environments (or leak around egress
        // controls).
        let builder = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(25))
            .connect_timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::limited(5));
        let http = crate::with_egress_proxy(builder).build()?;
        Ok(SneakSession {
            http,
            jar: CookieJar::default(),
            max_attempts: 4,
            base_retry_delay: Duration::from_secs(2),
            attempts_made: 0,
        })
    }

    /// GET with challenge handling. Returns (status, body, challenged, etag, last_modified).
    /// `challenged` = true when every attempt hit a challenge page —
    /// the caller (ban math) must NOT count this as a rate signal.
    /// ETag/Last-Modified are captured for provenance (conditional requests
    /// are a future optimization; today we just record them honestly).
    pub fn get(&mut self, url: &str) -> (Option<u16>, Vec<u8>, bool, Option<String>, Option<String>) {
        let host = url::Url::parse(url)
            .ok()
            .and_then(|u| u.host_str().map(str::to_string))
            .unwrap_or_default();
        let mut challenged = false;
        let mut etag = None;
        let mut last_modified = None;
        for attempt in 0..self.max_attempts {
            self.attempts_made += 1;
            if attempt > 0 {
                std::thread::sleep(retry_delay(attempt, self.base_retry_delay));
            }
            let mut req = self
                .http
                .get(url)
                .header(reqwest::header::USER_AGENT, ua_for_attempt(attempt as usize))
                .header(reqwest::header::ACCEPT, "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8")
                .header(reqwest::header::ACCEPT_LANGUAGE, "en-US,en;q=0.9");
            if let Some(cookie) = self.jar.header_for(&host) {
                req = req.header(reqwest::header::COOKIE, cookie);
            }
            let resp = match req.send() {
                Ok(r) => r,
                Err(_) => continue,
            };
            self.jar.store(&host, resp.headers());
            let status = resp.status().as_u16();
            etag = resp
                .headers()
                .get(reqwest::header::ETAG)
                .and_then(|v| v.to_str().ok())
                .map(str::to_string);
            last_modified = resp
                .headers()
                .get(reqwest::header::LAST_MODIFIED)
                .and_then(|v| v.to_str().ok())
                .map(str::to_string);
            let body: Vec<u8> = resp.bytes().map(|b| b.to_vec()).unwrap_or_default();
            if status == 403 && is_challenge_page(&body) {
                challenged = true;
                continue; // rotate UA (next attempt); jar keeps planted cookies
            }
            return (Some(status), body, false, etag, last_modified);
        }
        (None, Vec::new(), challenged, etag, last_modified)
    }

    pub fn attempts_made(&self) -> u32 {
        self.attempts_made
    }

    pub fn jar_size(&self) -> usize {
        self.jar.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ua_pool_is_real_browsers() {
        assert_eq!(SNEAK_UAS.len(), 8);
        for ua in SNEAK_UAS {
            assert!(ua.starts_with("Mozilla/5.0"), "not a browser UA: {ua}");
        }
        // rotation actually rotates
        assert_ne!(ua_for_attempt(0), ua_for_attempt(1));
        assert_eq!(ua_for_attempt(0), ua_for_attempt(SNEAK_UAS.len()));
    }

    #[test]
    fn challenge_detection() {
        assert!(is_challenge_page(b"<html><title>Just a moment...</title>"));
        assert!(is_challenge_page(b"cf-challenge-form __cf_bm cookie"));
        assert!(is_challenge_page(b"Attention Required! | Cloudflare"));
        assert!(!is_challenge_page(b"<html><body>hello world</body></html>"));
        assert!(!is_challenge_page(b""));
    }

    #[test]
    fn retry_delay_grows_with_jitter() {
        let d1 = retry_delay(1, Duration::from_secs(2));
        let d3 = retry_delay(3, Duration::from_secs(2));
        assert!(d1 >= Duration::from_secs(2) && d1 < Duration::from_secs(3));
        assert!(d3 >= Duration::from_secs(6) && d3 < Duration::from_secs(7));
    }

    #[test]
    fn sneak_session_builds() {
        let s = SneakSession::new().expect("builds");
        assert_eq!(s.max_attempts, 4);
    }

    #[test]
    fn cookie_jar_stores_and_replays() {
        use reqwest::header::{HeaderMap, HeaderValue, SET_COOKIE};
        let mut jar = CookieJar::default();
        let mut headers = HeaderMap::new();
        headers.append(
            SET_COOKIE,
            HeaderValue::from_static("cf_clearance=abc123; Path=/; Domain=.example.com"),
        );
        headers.append(SET_COOKIE, HeaderValue::from_static("__cf_bm=xyz; Path=/"));
        jar.store("example.com", &headers);
        assert_eq!(jar.len(), 2);
        let h = jar.header_for("example.com").expect("cookies present");
        assert!(h.contains("cf_clearance=abc123"));
        assert!(h.contains("__cf_bm=xyz"));
        // subdomain match
        assert!(jar.header_for("www.example.com").is_some());
        // other host: nothing
        assert!(jar.header_for("other.org").is_none());
    }
}
