//! krx-health (krx-18): scraper health monitor.
//!
//! Reads receipts.jsonl and maintains per-scraper health:
//! - consecutive failures / successes, last status, last error
//! - AUTO-DISABLE: a scraper with >= MAX_CONSECUTIVE_FAILURES consecutive
//!   failures is disabled (no more fetches) until manually re-enabled.
//! - alerts: human-readable list of state changes (newly dead, recovered).
//!
//! The monitor never deletes data; it only flips the enabled flag and
//! records why. Re-enable is explicit (operator action), never automatic —
//! a flapping source must be inspected, not silently resurrected.

use chrono::{DateTime, Utc};
use krx_core::Receipt;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Consecutive failures before auto-disable.
pub const MAX_CONSECUTIVE_FAILURES: u32 = 5;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScraperHealth {
    pub scraper_id: String,
    pub category: String,
    pub enabled: bool,
    pub consecutive_failures: u32,
    pub consecutive_successes: u32,
    pub total_fetches: u64,
    pub total_items: u64,
    pub last_status: Option<u16>,
    pub last_error: Option<String>,
    pub last_fetch: Option<DateTime<Utc>>,
    pub disabled_at: Option<DateTime<Utc>>,
    pub disabled_reason: Option<String>,
}

impl ScraperHealth {
    pub fn new(scraper_id: &str, category: &str) -> Self {
        ScraperHealth {
            scraper_id: scraper_id.to_string(),
            category: category.to_string(),
            enabled: true,
            consecutive_failures: 0,
            consecutive_successes: 0,
            total_fetches: 0,
            total_items: 0,
            last_status: None,
            last_error: None,
            last_fetch: None,
            disabled_at: None,
            disabled_reason: None,
        }
    }

    /// Ingest one receipt. Returns an alert string on state change, if any.
    pub fn ingest(&mut self, receipt: &Receipt, item_count: usize) -> Option<String> {
        self.total_fetches += 1;
        self.last_fetch = Some(receipt.fetched_at);
        self.last_status = receipt.status_code;
        let ok = receipt.error.is_none()
            && receipt.status_code.map(|s| (200..300).contains(&s)).unwrap_or(false);
        if ok {
            let was_dead = self.consecutive_failures >= MAX_CONSECUTIVE_FAILURES;
            self.consecutive_failures = 0;
            self.consecutive_successes += 1;
            self.total_items += item_count as u64;
            self.last_error = None;
            if was_dead {
                // Still disabled — recovery requires explicit re-enable.
                return Some(format!(
                    "RECOVERED-BUT-DISABLED {}: fetch succeeded while disabled; operator must re-enable",
                    self.scraper_id
                ));
            }
            None
        } else {
            self.consecutive_failures += 1;
            self.consecutive_successes = 0;
            self.last_error = receipt
                .error
                .clone()
                .or_else(|| receipt.status_code.map(|s| format!("http {s}")));
            if self.enabled && self.consecutive_failures >= MAX_CONSECUTIVE_FAILURES {
                self.enabled = false;
                self.disabled_at = Some(Utc::now());
                self.disabled_reason = Some(format!(
                    "{} consecutive failures; last: {}",
                    self.consecutive_failures,
                    self.last_error.as_deref().unwrap_or("unknown")
                ));
                return Some(format!(
                    "AUTO-DISABLED {}: {}",
                    self.scraper_id,
                    self.disabled_reason.as_deref().unwrap()
                ));
            }
            None
        }
    }

    /// Re-enable a disabled scraper. Fail-closed (RT-A2-002):
    /// - operator must be non-empty.
    /// - if KRAMPUS_OPERATORS is set (comma-separated allowlist), the operator
    ///   must be listed. If unset, any non-empty operator is accepted (the
    ///   human running the tool is the authority) but the action is logged.
    /// Returns true if re-enabled, false if refused.
    pub fn re_enable(&mut self, operator: &str) -> bool {
        let op = operator.trim();
        if op.is_empty() {
            return false;
        }
        if let Ok(allowlist) = std::env::var("KRAMPUS_OPERATORS") {
            let allowed = allowlist.split(',').map(str::trim).any(|a| a == op);
            if !allowed {
                eprintln!("krx-health: re_enable refused for unauthorized operator '{op}'");
                return false;
            }
        }
        self.enabled = true;
        self.consecutive_failures = 0;
        self.disabled_at = None;
        self.disabled_reason = Some(format!("manually re-enabled by {op}"));
        eprintln!("krx-health: {} re-enabled by operator '{op}'", self.scraper_id);
        true
    }
}

#[derive(Debug, Default)]
pub struct HealthMonitor {
    health: HashMap<String, ScraperHealth>,
    pub alerts: Vec<String>,
}

impl HealthMonitor {
    pub fn new() -> Self {
        HealthMonitor {
            health: HashMap::new(),
            alerts: Vec::new(),
        }
    }

    pub fn register(&mut self, scraper_id: &str, category: &str) {
        self.health
            .entry(scraper_id.to_string())
            .or_insert_with(|| ScraperHealth::new(scraper_id, category));
    }

    /// Ingest receipts.jsonl lines; item_counts maps receipt_id -> item count.
    pub fn ingest_receipts(&mut self, jsonl: &str, item_counts: &HashMap<String, usize>) {
        for line in jsonl.lines() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let Ok(receipt): Result<Receipt, _> = serde_json::from_str(line) else {
                continue;
            };
            if !receipt.verify() {
                self.alerts.push(format!(
                    "RECEIPT-TAMPER {}: id does not match payload — skipped",
                    receipt.receipt_id
                ));
                continue;
            }
            self.register(&receipt.scraper_id, &receipt.category);
            let count = item_counts.get(&receipt.receipt_id).copied().unwrap_or(0);
            if let Some(h) = self.health.get_mut(&receipt.scraper_id) {
                if let Some(alert) = h.ingest(&receipt, count) {
                    self.alerts.push(alert);
                }
            }
        }
    }

    pub fn get(&self, scraper_id: &str) -> Option<&ScraperHealth> {
        self.health.get(scraper_id)
    }

    pub fn disabled(&self) -> Vec<&ScraperHealth> {
        let mut v: Vec<_> = self.health.values().filter(|h| !h.enabled).collect();
        v.sort_by(|a, b| a.scraper_id.cmp(&b.scraper_id));
        v
    }

    pub fn summary(&self) -> serde_json::Value {
        let total = self.health.len();
        let disabled = self.health.values().filter(|h| !h.enabled).count();
        let failing: Vec<&str> = self
            .health
            .values()
            .filter(|h| h.enabled && h.consecutive_failures > 0)
            .map(|h| h.scraper_id.as_str())
            .collect();
        serde_json::json!({
            "total": total,
            "enabled": total - disabled,
            "disabled": disabled,
            "currently_failing": failing,
            "alerts": self.alerts,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use krx_core::receipt::Receipt;

    fn fail_receipt(id: &str) -> Receipt {
        Receipt::new(id, "news", "https://e.com", Utc::now(), Some(500), b"", 1, Some("boom".into()), "0.1.0", true, "web")
    }
    fn ok_receipt(id: &str) -> Receipt {
        Receipt::new(id, "news", "https://e.com", Utc::now(), Some(200), b"x", 1, None, "0.1.0", true, "web")
    }

    #[test]
    fn auto_disable_after_five_failures() {
        let mut m = HealthMonitor::new();
        m.register("s1", "news");
        let counts = HashMap::new();
        for _ in 0..4 {
            let r = fail_receipt("s1");
            let line = serde_json::to_string(&r).unwrap();
            m.ingest_receipts(&line, &counts);
            assert!(m.get("s1").unwrap().enabled);
        }
        let r = fail_receipt("s1");
        m.ingest_receipts(&serde_json::to_string(&r).unwrap(), &counts);
        assert!(!m.get("s1").unwrap().enabled, "must auto-disable at 5");
        assert!(m.alerts.iter().any(|a| a.contains("AUTO-DISABLED")));
    }

    #[test]
    fn tampered_receipt_rejected() {
        let mut m = HealthMonitor::new();
        let mut r = ok_receipt("s1");
        r.bytes = 99999; // tamper
        m.ingest_receipts(&serde_json::to_string(&r).unwrap(), &HashMap::new());
        assert!(m.alerts.iter().any(|a| a.contains("RECEIPT-TAMPER")));
        assert!(m.get("s1").is_none(), "tampered receipt must not create health state");
    }

    #[test]
    fn recovery_needs_operator() {
        let mut m = HealthMonitor::new();
        m.register("s1", "news");
        let counts = HashMap::new();
        for _ in 0..5 {
            let r = fail_receipt("s1");
            m.ingest_receipts(&serde_json::to_string(&r).unwrap(), &counts);
        }
        assert!(!m.get("s1").unwrap().enabled);
        let r = ok_receipt("s1");
        m.ingest_receipts(&serde_json::to_string(&r).unwrap(), &counts);
        assert!(!m.get("s1").unwrap().enabled, "no silent resurrection");
        assert!(m.alerts.iter().any(|a| a.contains("RECOVERED-BUT-DISABLED")));
        m.health.get_mut("s1").unwrap().re_enable("zackary");
        assert!(m.get("s1").unwrap().enabled);
    }

    #[test]
    fn re_enable_rejects_empty_operator() {
        let mut m = HealthMonitor::new();
        m.register("s1", "news");
        let h = m.health.get_mut("s1").unwrap();
        h.enabled = false;
        assert!(!h.re_enable(""), "empty operator must be refused");
        assert!(!h.enabled);
        assert!(h.re_enable("zackary"));
        assert!(h.enabled);
    }
}
