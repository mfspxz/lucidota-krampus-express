//! krx-scheduler (krx-003): polite scheduling with backoff.
//!
//! The scheduler owns *when* scrapers run. Rules:
//! - Each scraper has a fixed interval (default 1h). Runs are ordered
//!   deterministically by (next_run, scraper_id) — no random jitter.
//! - Consecutive failures back off exponentially per scraper (cap: interval*8).
//! - A success resets the backoff. State persists to JSON so restarts are
//!   honest about history.
//! - Per-host politeness lives in krx-core's Politeness; the scheduler never
//!   bypasses it.

use chrono::{DateTime, Duration as ChronoDuration, Utc};
use krx_core::source::SourceSpec;
use serde::{Deserialize, Serialize};
use serde::de::Error as DeError;
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScraperState {
    pub scraper_id: String,
    pub interval_secs: u64,
    pub next_run: DateTime<Utc>,
    pub consecutive_failures: u32,
    pub last_success: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
    pub runs: u64,
}

impl ScraperState {
    pub fn new(scraper_id: &str, interval_secs: u64) -> Self {
        ScraperState {
            scraper_id: scraper_id.to_string(),
            interval_secs,
            next_run: Utc::now(),
            consecutive_failures: 0,
            last_success: None,
            last_error: None,
            runs: 0,
        }
    }

    /// Backoff: interval * 2^failures, capped at interval*8, min interval.
    fn backoff_secs(&self) -> u64 {
        let mult = 1u64 << self.consecutive_failures.min(3);
        self.interval_secs * mult
    }

    pub fn record_success(&mut self) {
        self.consecutive_failures = 0;
        self.last_success = Some(Utc::now());
        self.last_error = None;
        self.runs += 1;
        self.next_run = Utc::now() + ChronoDuration::seconds(self.interval_secs as i64);
    }

    pub fn record_failure(&mut self, err: &str) {
        self.consecutive_failures += 1;
        self.last_error = Some(err.chars().take(300).collect());
        self.runs += 1;
        self.next_run = Utc::now() + ChronoDuration::seconds(self.backoff_secs() as i64);
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Scheduler {
    states: HashMap<String, ScraperState>,
    pub default_interval_secs: u64,
}

impl Scheduler {
    pub fn new(default_interval_secs: u64) -> Self {
        Scheduler {
            states: HashMap::new(),
            default_interval_secs,
        }
    }

    pub fn register(&mut self, spec: &SourceSpec) {
        self.states.entry(spec.id.clone()).or_insert_with(|| {
            ScraperState::new(&spec.id, self.default_interval_secs)
        });
    }

    pub fn register_all(&mut self, specs: &[SourceSpec]) {
        for s in specs {
            self.register(s);
        }
    }

    /// Scrapers due now, in deterministic order: (next_run, scraper_id).
    pub fn due(&self, now: DateTime<Utc>) -> Vec<String> {
        let mut due: Vec<&ScraperState> = self
            .states
            .values()
            .filter(|s| s.next_run <= now)
            .collect();
        due.sort_by(|a, b| (a.next_run, &a.scraper_id).cmp(&(b.next_run, &b.scraper_id)));
        due.iter().map(|s| s.scraper_id.clone()).collect()
    }

    pub fn record_success(&mut self, scraper_id: &str) {
        if let Some(s) = self.states.get_mut(scraper_id) {
            s.record_success();
        }
    }

    pub fn record_failure(&mut self, scraper_id: &str, err: &str) {
        if let Some(s) = self.states.get_mut(scraper_id) {
            s.record_failure(err);
        }
    }

    pub fn state(&self, scraper_id: &str) -> Option<&ScraperState> {
        self.states.get(scraper_id)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("scheduler serializes")
    }

    pub fn from_json(s: &str) -> Result<Self, serde_json::Error> {
        let sched: Self = serde_json::from_str(s)?;
        // Fail closed on hostile/corrupt state (RT-A2-004):
        // - interval_secs: 0 => busy-loop hammering the target. Floor at 60s.
        // - interval_secs huge => effectively never runs. Cap at 7 days.
        // - next_run far future => silent suppression. Must be within 30 days.
        // - next_run far past => treat as due now (clamp, don't reject).
        let now = Utc::now();
        for (id, st) in &sched.states {
            if st.interval_secs < 60 || st.interval_secs > 604800 {
                return Err(DeError::custom(format!(
                    "scraper {id}: interval_secs {} out of [60, 604800]",
                    st.interval_secs
                )));
            }
            let max_future = now + ChronoDuration::days(30);
            if st.next_run > max_future {
                return Err(DeError::custom(format!(
                    "scraper {id}: next_run {} more than 30d in future",
                    st.next_run
                )));
            }
        }
        Ok(sched)
    }

    pub fn len(&self) -> usize {
        self.states.len()
    }

    pub fn is_empty(&self) -> bool {
        self.states.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn due_order_is_deterministic() {
        let mut sch = Scheduler::new(60);
        let mk = |id: &str| SourceSpec::new(id, "news", id, "https://e.com", krx_core::ParserKind::Feed);
        sch.register(&mk("b"));
        sch.register(&mk("a"));
        // pin identical next_run: order must then fall back to scraper_id
        let t = Utc::now();
        for id in ["a", "b"] {
            sch.states.get_mut(id).unwrap().next_run = t;
        }
        let due = sch.due(t + ChronoDuration::seconds(1));
        assert_eq!(due, vec!["a".to_string(), "b".to_string()]);
    }

    #[test]
    fn failure_backs_off_and_success_resets() {
        let mut sch = Scheduler::new(60);
        let spec = SourceSpec::new("s", "news", "s", "https://e.com", krx_core::ParserKind::Feed);
        sch.register(&spec);
        sch.record_failure("s", "boom");
        let st = sch.state("s").unwrap();
        assert_eq!(st.consecutive_failures, 1);
        assert!(st.next_run > Utc::now() + ChronoDuration::seconds(100));
        sch.record_success("s");
        let st = sch.state("s").unwrap();
        assert_eq!(st.consecutive_failures, 0);
    }

    #[test]
    fn state_persists() {
        let mut sch = Scheduler::new(60);
        let spec = SourceSpec::new("s", "news", "s", "https://e.com", krx_core::ParserKind::Feed);
        sch.register(&spec);
        let json = sch.to_json();
        let back = Scheduler::from_json(&json).unwrap();
        assert_eq!(back.len(), 1);
    }

    #[test]
    fn rejects_zero_interval() {
        let json = r#"{"states":{"s":{"scraper_id":"s","interval_secs":0,"next_run":"2026-10-09T00:00:00Z","consecutive_failures":0,"last_success":null,"last_error":null,"runs":0}},"default_interval_secs":60}"#;
        assert!(Scheduler::from_json(json).is_err(), "interval 0 must be rejected");
    }

    #[test]
    fn rejects_far_future_next_run() {
        let json = r#"{"states":{"s":{"scraper_id":"s","interval_secs":60,"next_run":"2099-01-01T00:00:00Z","consecutive_failures":0,"last_success":null,"last_error":null,"runs":0}},"default_interval_secs":60}"#;
        assert!(Scheduler::from_json(json).is_err(), "far-future next_run must be rejected");
    }
}
