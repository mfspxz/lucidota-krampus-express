//! Ban math: per-host adaptive request-rate control.
//!
//! Zack's question, verbatim from the TINSEL sessions: "how many /s calls
//! does that get the website? and we have cloudfare sneak thru so its
//! literally wahat? An auto ban from something else"
//!
//! Answer, encoded: don't guess a rate — MEASURE it. AIMD (additive
//! increase, multiplicative decrease) per host, driven by observed server
//! signals:
//!   - 2xx: interval shrinks additively toward the floor (go faster).
//!   - 429/503: interval doubles toward the ceiling (back off hard).
//!   - 403 + challenge markers: NOT a ban signal — route to sneak-thru
//!     retry instead (see sneak.rs); the interval is left alone.
//!   - other 4xx/5xx: interval nudged up mildly.
//!
//! Pure math, no clock in the controller itself (the caller timestamps).

use std::collections::HashMap;
use std::time::Duration;

/// Signals the controller understands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostSignal {
    /// 2xx — server is happy, speed up.
    Success,
    /// 429 or 503 — explicit rate/ban signal, back off hard.
    RateLimited,
    /// 403 with Cloudflare challenge markers — not a ban, sneak-thru's job.
    Challenge,
    /// Other 4xx/5xx — mild caution.
    Error,
}

impl HostSignal {
    pub fn from_status(status: u16, challenge_markers: bool) -> Self {
        // Challenge check FIRST: a 503 with Cloudflare markers is a challenge
        // page, not a rate signal. Misclassifying it as RateLimited would
        // double the ban-math interval for a non-ban event.
        if challenge_markers && matches!(status, 403 | 503) {
            return HostSignal::Challenge;
        }
        match status {
            200..=299 => HostSignal::Success,
            429 | 503 => HostSignal::RateLimited,
            _ => HostSignal::Error,
        }
    }
}

#[derive(Debug, Clone)]
struct HostController {
    /// Current target gap between requests to this host.
    interval: Duration,
}

impl HostController {
    fn new(floor: Duration) -> Self {
        // Start at 4x floor: probe upward cautiously on unknown hosts.
        HostController {
            interval: floor.mul_f32(4.0),
        }
    }

    fn observe(&mut self, signal: HostSignal, floor: Duration, ceiling: Duration) {
        match signal {
            HostSignal::Success => {
                // Additive increase: shave 10% off the interval, not below floor.
                let next = self.interval.mul_f32(0.9);
                self.interval = next.max(floor);
            }
            HostSignal::RateLimited => {
                // Multiplicative decrease: double, not above ceiling.
                let next = self.interval.mul_f32(2.0).max(Duration::from_secs(1));
                self.interval = next.min(ceiling);
            }
            HostSignal::Challenge => {
                // Not a rate signal — sneak-thru handles it. Leave interval alone.
            }
            HostSignal::Error => {
                // Mild caution: +25%.
                let next = self.interval.mul_f32(1.25);
                self.interval = next.min(ceiling);
            }
        }
    }
}

/// Per-host AIMD rate controller shared across the fleet.
pub struct BanMath {
    hosts: HashMap<String, HostController>,
    pub floor: Duration,
    pub ceiling: Duration,
}

impl BanMath {
    pub fn new() -> Self {
        Self::with_bounds(Duration::from_millis(50), Duration::from_secs(300))
    }

    pub fn with_bounds(floor: Duration, ceiling: Duration) -> Self {
        BanMath {
            hosts: HashMap::new(),
            floor,
            ceiling,
        }
    }

    fn host_of(url: &str) -> Option<String> {
        url::Url::parse(url).ok()?.host_str().map(|s| s.to_ascii_lowercase())
    }

    /// Record an observed signal for the URL's host.
    pub fn observe(&mut self, url: &str, signal: HostSignal) {
        let Some(host) = Self::host_of(url) else {
            return;
        };
        let floor = self.floor;
        let ceiling = self.ceiling;
        self.hosts
            .entry(host)
            .or_insert_with(|| HostController::new(floor))
            .observe(signal, floor, ceiling);
    }

    /// Convenience: observe from an HTTP status code.
    pub fn observe_status(&mut self, url: &str, status: u16, challenge_markers: bool) {
        self.observe(url, HostSignal::from_status(status, challenge_markers));
    }

    /// Current suggested gap before the next request to this host's URL.
    pub fn suggested_delay(&self, url: &str) -> Duration {
        let Some(host) = Self::host_of(url) else {
            return self.floor;
        };
        self.hosts.get(&host).map(|c| c.interval).unwrap_or(self.floor.mul_f32(4.0))
    }

    /// Current requests/second estimate for a host (0.0 = unknown).
    pub fn rate_per_sec(&self, host: &str) -> f64 {
        match self.hosts.get(host) {
            Some(c) if c.interval.as_secs_f64() > 0.0 => 1.0 / c.interval.as_secs_f64(),
            _ => 0.0,
        }
    }

    pub fn host_count(&self) -> usize {
        self.hosts.len()
    }
}

impl Default for BanMath {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn success_drives_interval_to_floor() {
        let mut b = BanMath::with_bounds(Duration::from_millis(50), Duration::from_secs(300));
        let url = "https://example.com/a";
        for _ in 0..100 {
            b.observe(url, HostSignal::Success);
        }
        assert_eq!(b.suggested_delay(url), Duration::from_millis(50));
    }

    #[test]
    fn rate_limit_doubles_interval() {
        let mut b = BanMath::new();
        let url = "https://example.com/a";
        let before = b.suggested_delay(url);
        b.observe(url, HostSignal::RateLimited);
        let after = b.suggested_delay(url);
        assert!(after > before, "429 must increase the interval");
        // sustained 429s approach the ceiling
        for _ in 0..20 {
            b.observe(url, HostSignal::RateLimited);
        }
        assert_eq!(b.suggested_delay(url), Duration::from_secs(300));
    }

    #[test]
    fn challenge_does_not_touch_interval() {
        let mut b = BanMath::new();
        let url = "https://example.com/a";
        let before = b.suggested_delay(url);
        b.observe(url, HostSignal::Challenge);
        assert_eq!(b.suggested_delay(url), before);
    }

    #[test]
    fn signal_classification() {
        assert_eq!(HostSignal::from_status(200, false), HostSignal::Success);
        assert_eq!(HostSignal::from_status(429, false), HostSignal::RateLimited);
        assert_eq!(HostSignal::from_status(503, false), HostSignal::RateLimited);
        assert_eq!(HostSignal::from_status(403, true), HostSignal::Challenge);
        assert_eq!(HostSignal::from_status(403, false), HostSignal::Error);
        assert_eq!(HostSignal::from_status(500, false), HostSignal::Error);
    }

    #[test]
    fn challenge_503_not_rate_limited() {
        // 503 WITH challenge markers = challenge page, not a ban signal.
        // Misclassifying doubles the interval for a non-ban event.
        assert_eq!(HostSignal::from_status(503, true), HostSignal::Challenge);
        // 503 WITHOUT markers is still a genuine rate/ban signal.
        assert_eq!(HostSignal::from_status(503, false), HostSignal::RateLimited);
    }

    #[test]
    fn rate_per_sec_math() {
        let mut b = BanMath::with_bounds(Duration::from_millis(100), Duration::from_secs(300));
        let url = "https://example.com/a";
        for _ in 0..100 {
            b.observe(url, HostSignal::Success);
        }
        // interval at floor 100ms -> 10 req/s
        let r = b.rate_per_sec("example.com");
        assert!((r - 10.0).abs() < 0.01, "rate was {r}");
        assert_eq!(b.rate_per_sec("unknown.invalid"), 0.0);
    }

    #[test]
    fn hosts_are_independent() {
        let mut b = BanMath::new();
        b.observe("https://a.example/x", HostSignal::RateLimited);
        b.observe("https://b.example/x", HostSignal::Success);
        assert!(b.suggested_delay("https://a.example/y") > b.suggested_delay("https://b.example/y"));
    }
}
