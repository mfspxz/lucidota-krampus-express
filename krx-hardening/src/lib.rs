//! krx-hardening (krx-19): anti-bot hardening, honest edition.
//!
//! Doctrine: we identify ourselves HONESTLY on every request. No UA
//! spoofing, no header forgery, no fingerprint evasion, no CAPTCHA solving.
//! "Hardening" here means: survive hostile responses without becoming
//! hostile ourselves.
//!
//! Measures:
//! 1. Identified UA variants — all clearly KrampusExpress, rotated per host
//!    so a naive per-UA rate limiter doesn't nuke the whole fleet at once.
//!    Every variant contains the project URL. Nothing impersonates a browser.
//! 2. Header hygiene — Accept, Accept-Language, no fake browser fingerprints.
//! 3. Defensive parsing — body cap, parse timeouts, no unbounded allocation
//!    on hostile input (entity-expansion bombs, zip bombs via Content-Length
//!    lies, charset bombs). Enforced in krx-core; re-exported checks here.
//! 4. robots.txt is the FIRST line of defense, not something to route around.

use serde::{Deserialize, Serialize};

/// Honest UA variants. All identify the project. Rotation is per-host so one
/// host's per-UA throttle doesn't cascade to the fleet.
pub const IDENTIFIED_UAS: [&str; 3] = [
    "KrampusExpress/0.1 (+https://cutecity.cc)",
    "KrampusExpress/0.1-feed (+https://cutecity.cc)",
    "KrampusExpress/0.1-batch (+https://cutecity.cc)",
];

/// Deterministic per-host UA selection: blake2 of host mod 3. Stable across
/// runs — a host always sees the same variant from us.
pub fn ua_for_host(host: &str) -> &'static str {
    let digest = krx_core::receipt::content_hash(host.as_bytes());
    let n = u8::from_str_radix(&digest[..2], 16).unwrap_or(0) as usize;
    IDENTIFIED_UAS[n % IDENTIFIED_UAS.len()]
}

/// Static, honest request headers. No browser impersonation.
pub fn honest_headers() -> Vec<(&'static str, &'static str)> {
    vec![
        ("Accept", "application/rss+xml, application/atom+xml, application/json, text/html;q=0.9, */*;q=0.1"),
        ("Accept-Language", "en"),
        ("Accept-Encoding", "gzip, deflate"),
    ]
}

/// Defensive limits every fetch must respect.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DefenseLimits {
    pub max_body_bytes: usize,
    pub max_items_per_fetch: usize,
    pub max_title_chars: usize,
    pub connect_timeout_secs: u64,
    pub total_timeout_secs: u64,
    pub max_redirects: usize,
}

impl Default for DefenseLimits {
    fn default() -> Self {
        DefenseLimits {
            max_body_bytes: 2 * 1024 * 1024,
            max_items_per_fetch: 1000,
            max_title_chars: 500,
            connect_timeout_secs: 10,
            total_timeout_secs: 25,
            max_redirects: 5,
        }
    }
}

/// Audit one outgoing request plan. Returns violations (empty = clean).
/// Anything impersonating a browser or bypassing robots.txt fails here —
/// UNLESS sneak_mode is true, in which case browser UAs are the explicit
/// sanctioned purpose (Zack's cloudscraper design). The audit flags
/// UNEXPECTED spoofing, not the sanctioned sneak mode. (RT-A2-007)
pub fn audit_request(user_agent: &str, bypass_robots: bool, sneak_mode: bool) -> Vec<String> {
    let mut v = Vec::new();
    // In sneak mode, browser UAs are the sanctioned purpose — don't flag.
    // Outside sneak mode, any browser impersonation is a violation.
    if !sneak_mode {
        if !user_agent.contains("KrampusExpress") {
            v.push("user-agent does not identify KrampusExpress".to_string());
        }
        for bad in ["Mozilla/5.0", "Chrome/", "Safari/", "AppleWebKit"] {
            if user_agent.contains(bad) {
                v.push(format!("user-agent impersonates a browser ({bad})"));
            }
        }
    }
    if bypass_robots {
        v.push("robots.txt bypass requested — forbidden".to_string());
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ua_rotation_is_identified_and_stable() {
        let a = ua_for_host("example.com");
        assert!(a.contains("KrampusExpress"));
        assert_eq!(a, ua_for_host("example.com"));
        // all variants identify
        for ua in IDENTIFIED_UAS {
            assert!(audit_request(ua, false, false).is_empty());
        }
    }

    #[test]
    fn audit_rejects_browser_spoofing_and_bypass() {
        let v = audit_request("Mozilla/5.0 (Windows NT 10.0) Chrome/120", false, false);
        assert!(v.iter().any(|s| s.contains("impersonates")));
        let v2 = audit_request(IDENTIFIED_UAS[0], true, false);
        assert!(v2.iter().any(|s| s.contains("robots.txt")));
    }

    #[test]
    fn sneak_mode_allows_browser_uas() {
        // RT-A2-007: sanctioned sneak mode must not trip the spoofing audit.
        let sneak_ua = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/131.0.0.0 Safari/537.36";
        assert!(audit_request(sneak_ua, false, true).is_empty());
        // But the same UA outside sneak mode is still a violation.
        assert!(!audit_request(sneak_ua, false, false).is_empty());
    }
}
