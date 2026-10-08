//! krx-exchange (krx-20): Krampus Express as an Exchange resource.
//!
//! Registers `res_scraper` with the Exchange governor via /v1/discover.
//! The resource enters as DISCOVERED — a listing, never capacity — and earns
//! evidence tiers through the normal ladder. Capability: `fetch` (one polite
//! fetch + parse + receipt for a given scraper id). Quota is isolated per
//! target host by the politeness layer in krx-core, so one abusive target
//! cannot starve the rest of the fleet.

use serde::{Deserialize, Serialize};

pub const RESOURCE_ID: &str = "res_scraper";
pub const PROVIDER_ID: &str = "krampus-express";
pub const CAPABILITY: &str = "fetch";

/// The discovery payload posted to the Exchange governor.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResourceDoc {
    pub provider_id: String,
    pub provider_name: String,
    pub resource: bool,
    pub notes: String,
    pub evidence_source: String,
    pub capabilities: Vec<CapabilityDoc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CapabilityDoc {
    pub name: String,
    pub input_schema: serde_json::Value,
    pub quota_isolation: String,
    pub cost_usd: f64,
}

impl ResourceDoc {
    pub fn new() -> Self {
        ResourceDoc {
            provider_id: PROVIDER_ID.to_string(),
            provider_name: "Krampus Express scraper fleet".to_string(),
            resource: true,
            notes: "144-scraper polite fleet (RSS/Atom + keyless JSON APIs). robots.txt enforced, per-host rate limits, receipt per fetch. See ~/workspace/krampus-express.".to_string(),
            evidence_source: "krampus-builder-2026-10-06".to_string(),
            capabilities: vec![CapabilityDoc {
                name: CAPABILITY.to_string(),
                input_schema: serde_json::json!({
                    "type": "object",
                    "required": ["scraper_id"],
                    "properties": {
                        "scraper_id": {"type": "string", "description": "e.g. news-cbc-top"},
                        "batch": {"type": "string", "description": "optional category filter"}
                    }
                }),
                quota_isolation: "per-target-host (krx-core politeness)".to_string(),
                cost_usd: 0.0,
            }],
        }
    }

    /// The exact JSON body for POST /v1/discover (resource flag lives in our
    /// own doc; the governor's discover schema takes provider fields).
    pub fn discover_body(&self) -> serde_json::Value {
        serde_json::json!({
            "provider_id": self.provider_id,
            "provider_name": self.provider_name,
            "resource": self.resource,
            "notes": self.notes,
            "evidence_source": self.evidence_source,
        })
    }
}

impl Default for ResourceDoc {
    fn default() -> Self {
        Self::new()
    }
}

/// A job request the Exchange can route to a Krampus worker.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FetchJob {
    pub scraper_id: String,
    pub batch: Option<String>,
}

impl FetchJob {
    /// Validate without executing: scraper id must be known to the fleet.
    pub fn validate(&self, known_ids: &[String]) -> Result<(), String> {
        if known_ids.iter().any(|id| id == &self.scraper_id) {
            Ok(())
        } else {
            Err(format!("unknown scraper_id: {}", self.scraper_id))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discover_body_shape() {
        let doc = ResourceDoc::new();
        let b = doc.discover_body();
        assert_eq!(b["provider_id"], "krampus-express");
        assert_eq!(b["resource"], true);
        assert!(doc.capabilities[0].cost_usd == 0.0);
    }

    #[test]
    fn job_validation_rejects_unknown() {
        let known = vec!["news-cbc-top".to_string()];
        assert!(FetchJob { scraper_id: "news-cbc-top".into(), batch: None }.validate(&known).is_ok());
        assert!(FetchJob { scraper_id: "nope".into(), batch: None }.validate(&known).is_err());
    }
}
