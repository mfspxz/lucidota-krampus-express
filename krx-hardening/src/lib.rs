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

/// DELETED 2026-10-10 (R-6 brutal-audit): the request-plan auditor was removed.
/// It returned violation strings with NO consumer and NO enforcement gate —
/// no code path ever called it except its own unit tests — so it was a
/// tripwire that generated the appearance of a control. The honest-UA
/// doctrine survives as construction, not detection: IDENTIFIED_UAS,
/// ua_for_host, and honest_headers build identified requests by default;
/// the aggressive throttle mode is the sanctioned default (his order).
/// See AUDIT-APPLICATION.md R-6.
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
            assert!(ua.contains("KrampusExpress"));
        }
    }
}
