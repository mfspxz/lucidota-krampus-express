//! Politeness: robots.txt compliance, per-host rate limiting, backoff.
//!
//! Rules (non-negotiable):
//! - robots.txt is fetched per host and cached for 24h. A Disallow on the
//!   path means we do NOT fetch. No exceptions, no bypass flag.
//! - Minimum 2s between requests to the same host (crawl-delay wins if larger).
//! - 429 / 503 responses trigger exponential backoff per host (cap 10 min).
//! - All state is in-memory and host-scoped. No global lock contention.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Our robot names, in preference order, for robots.txt record matching.
const ROBOT_NAMES: [&str; 2] = ["krampusexpress", "*"];

/// Decision for a single URL.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RobotsDecision {
    Allowed,
    /// Explicitly disallowed by robots.txt — never fetch.
    Disallowed,
    /// robots.txt missing/unparseable — default allow with conservative delay.
    UnknownAllow,
}

#[derive(Debug, Clone)]
struct RobotRules {
    disallow: Vec<String>,
    allow: Vec<String>,
    crawl_delay_secs: u64,
}

impl RobotRules {
    /// RFC 9309 group parser: collect (user-agents, rules) groups, then apply
    /// only the groups whose UA is the MOST SPECIFIC match for us. A specific
    /// match (e.g. "krampusexpress") always beats the "*" group — the wildcard
    /// is a fallback, never an addition.
    fn parse(body: &str) -> Self {
        let mut groups: Vec<(Vec<String>, Vec<(String, String)>)> = Vec::new();
        let mut cur_uas: Vec<String> = Vec::new();
        let mut cur_rules: Vec<(String, String)> = Vec::new();
        let mut in_rules = false;
        for raw in body.lines() {
            let line = raw.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            let Some((k, v)) = line.split_once(':') else {
                continue;
            };
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim().to_string();
            if key == "user-agent" {
                if in_rules {
                    groups.push((cur_uas, cur_rules));
                    cur_uas = Vec::new();
                    cur_rules = Vec::new();
                    in_rules = false;
                }
                cur_uas.push(val.to_ascii_lowercase());
            } else if matches!(key.as_str(), "disallow" | "allow" | "crawl-delay") {
                in_rules = true;
                cur_rules.push((key, val));
            }
        }
        if !cur_uas.is_empty() || !cur_rules.is_empty() {
            groups.push((cur_uas, cur_rules));
        }

        // Specificity: a record UA matches us if it equals or is a prefix of
        // our product token. Specific matches beat "*".
        let matches_us = |ua: &str| {
            ua != "*"
                && ROBOT_NAMES.iter().any(|n| {
                    *n != "*" && (*ua == **n || n.starts_with(ua))
                })
        };
        let mut specific = Vec::new();
        let mut wildcard = Vec::new();
        for g in &groups {
            if g.0.iter().any(|ua| matches_us(ua)) {
                specific.push(g);
            } else if g.0.iter().any(|ua| ua == "*") {
                wildcard.push(g);
            }
        }
        let winners: Vec<&(Vec<String>, Vec<(String, String)>)> =
            if specific.is_empty() { wildcard } else { specific };

        let mut rules = RobotRules {
            disallow: Vec::new(),
            allow: Vec::new(),
            crawl_delay_secs: 0,
        };
        for (_, rs) in winners {
            for (k, v) in rs {
                match k.as_str() {
                    "disallow" if !v.is_empty() => rules.disallow.push(v.clone()),
                    "allow" => rules.allow.push(v.clone()),
                    "crawl-delay" => {
                        if let Ok(d) = v.parse::<u64>() {
                            rules.crawl_delay_secs = rules.crawl_delay_secs.max(d);
                        }
                    }
                    _ => {}
                }
            }
        }
        rules
    }

    fn check(&self, path: &str) -> RobotsDecision {
        // Longest matching rule wins; Allow beats Disallow on ties.
        let mut best_allow = 0usize;
        let mut best_disallow = 0usize;
        for a in &self.allow {
            if path.starts_with(a) {
                best_allow = best_allow.max(a.len());
            }
        }
        for d in &self.disallow {
            if path.starts_with(d) {
                best_disallow = best_disallow.max(d.len());
            }
        }
        if best_disallow == 0 && best_allow == 0 {
            RobotsDecision::Allowed
        } else if best_allow >= best_disallow {
            RobotsDecision::Allowed
        } else {
            RobotsDecision::Disallowed
        }
    }
}

#[derive(Debug)]
struct HostState {
    rules: Option<RobotRules>,
    rules_fetched_at: Option<Instant>,
    last_request: Option<Instant>,
    backoff_until: Option<Instant>,
    backoff_secs: u64,
}

impl Default for HostState {
    fn default() -> Self {
        HostState {
            rules: None,
            rules_fetched_at: None,
            last_request: None,
            backoff_until: None,
            backoff_secs: 0,
        }
    }
}

/// Enforces politeness across all scrapers sharing one client.
pub struct Politeness {
    inner: Mutex<HashMap<String, HostState>>,
    pub min_delay: Duration,
    pub robots_ttl: Duration,
}

impl Politeness {
    pub fn new() -> Self {
        Politeness {
            inner: Mutex::new(HashMap::new()),
            min_delay: Duration::from_secs(2),
            robots_ttl: Duration::from_secs(24 * 3600),
        }
    }

    fn host_of(url: &str) -> Option<String> {
        url::Url::parse(url).ok()?.host_str().map(|s| s.to_ascii_lowercase())
    }

    /// Record freshly fetched robots.txt for a host.
    pub fn set_robots(&self, host: &str, body: &str) {
        let mut m = self.inner.lock().expect("politeness lock");
        let st = m.entry(host.to_string()).or_default();
        st.rules = Some(RobotRules::parse(body));
        st.rules_fetched_at = Some(Instant::now());
    }

    /// robots.txt fetch failed — treat as unknown-allow, don't cache rules.
    pub fn robots_fetch_failed(&self, host: &str) {
        let mut m = self.inner.lock().expect("politeness lock");
        let st = m.entry(host.to_string()).or_default();
        st.rules = None;
        st.rules_fetched_at = Some(Instant::now());
    }

    /// Should we fetch this URL right now? Returns the decision and how long
    /// to wait first (Duration::ZERO = go now).
    pub fn check(&self, url: &str) -> (RobotsDecision, Duration) {
        let Some(host) = Self::host_of(url) else {
            return (RobotsDecision::UnknownAllow, Duration::ZERO);
        };
        let path = url::Url::parse(url)
            .map(|u| {
                let mut p = u.path().to_string();
                if let Some(q) = u.query() {
                    p.push('?');
                    p.push_str(q);
                }
                p
            })
            .unwrap_or_else(|_| "/".to_string());
        let mut m = self.inner.lock().expect("politeness lock");
        let st = m.entry(host).or_default();

        let decision = match &st.rules {
            Some(r) => r.check(&path),
            None => RobotsDecision::UnknownAllow,
        };
        if decision == RobotsDecision::Disallowed {
            return (decision, Duration::ZERO);
        }

        let now = Instant::now();
        let mut wait = Duration::ZERO;
        if let Some(until) = st.backoff_until {
            if now < until {
                wait = until - now;
            }
        }
        let delay = st
            .rules
            .as_ref()
            .map(|r| Duration::from_secs(r.crawl_delay_secs))
            .unwrap_or(self.min_delay)
            .max(self.min_delay);
        if let Some(last) = st.last_request {
            let elapsed = now.duration_since(last);
            if elapsed < delay {
                wait = wait.max(delay - elapsed);
            }
        }
        (decision, wait)
    }

    /// Called immediately before issuing the request (after waiting).
    pub fn mark_request(&self, url: &str) {
        if let Some(host) = Self::host_of(url) {
            let mut m = self.inner.lock().expect("politeness lock");
            m.entry(host).or_default().last_request = Some(Instant::now());
        }
    }

    /// Called after a response: success resets backoff, 429/503 escalates.
    pub fn mark_response(&self, url: &str, status: u16) {
        let Some(host) = Self::host_of(url) else {
            return;
        };
        let mut m = self.inner.lock().expect("politeness lock");
        let st = m.entry(host).or_default();
        if status == 429 || status == 503 {
            st.backoff_secs = (st.backoff_secs.max(2) * 2).min(600);
            if st.backoff_secs < 4 {
                st.backoff_secs = 4;
            }
            st.backoff_until = Some(Instant::now() + Duration::from_secs(st.backoff_secs));
        } else if status < 500 {
            st.backoff_secs = 0;
            st.backoff_until = None;
        }
    }

    pub fn needs_robots_refresh(&self, host: &str) -> bool {
        let m = self.inner.lock().expect("politeness lock");
        match m.get(host).and_then(|s| s.rules_fetched_at) {
            Some(t) => t.elapsed() > self.robots_ttl,
            None => true,
        }
    }
}

impl Default for Politeness {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn robots_disallow_respected() {
        let rules = RobotRules::parse("User-agent: *\nDisallow: /private/\nAllow: /private/ok\n");
        assert_eq!(rules.check("/private/secret"), RobotsDecision::Disallowed);
        assert_eq!(rules.check("/private/ok"), RobotsDecision::Allowed);
        assert_eq!(rules.check("/public"), RobotsDecision::Allowed);
    }

    #[test]
    fn robots_specific_ua_wins() {
        let body = "User-agent: krampusexpress\nDisallow: /x\n\nUser-agent: *\nDisallow: /y\n";
        let rules = RobotRules::parse(body);
        assert_eq!(rules.check("/x"), RobotsDecision::Disallowed);
        // "*" record does not apply once a specific record matched.
        assert_eq!(rules.check("/y"), RobotsDecision::Allowed);
    }

    #[test]
    fn backoff_escalates_and_resets() {
        let p = Politeness::new();
        let url = "https://example.com/feed";
        p.mark_response(url, 429);
        let (_, wait) = p.check(url);
        assert!(wait > Duration::ZERO);
        p.mark_response(url, 200);
        let (_, wait2) = p.check(url);
        assert_eq!(wait2, Duration::ZERO);
    }
}
