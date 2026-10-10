//! krx-provenance (krx-002): source tracking, normalization, reproducibility.
//!
//! Provenance binds every extracted Item back to the exact fetch that
//! produced it: the receipt id, the content hash, the scraper spec, and the
//! deterministic normalization pipeline (named steps + version) that turned
//! raw bytes into the canonical item. Re-running the pipeline on the same
//! bytes must yield the same item — that is the reproducibility contract.
//!
//! HONEST BOUND (R-8, 2026-10-10): these records are UNSIGNED. `content_hash`
//! and `verify_identity()` bind the item to the bytes the pipeline consumed;
//! they do NOT authenticate the producer. Anyone holding the bytes can mint
//! an identical record — verification power = reproducibility, not
//! provenance-authentication. No signature is claimed and none exists.

use chrono::{DateTime, Utc};
use krx_core::item::Item;
use serde::{Deserialize, Serialize};

/// Version of the normalization pipeline. Bump when a step changes; old
/// receipts stay interpretable because the version is recorded.
pub const NORMALIZATION_VERSION: &str = "1";

/// Named, deterministic normalization steps applied to every item.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Normalization {
    pub version: String,
    pub steps: Vec<String>,
}

impl Normalization {
    pub fn current() -> Self {
        Normalization {
            version: NORMALIZATION_VERSION.to_string(),
            steps: vec![
                "trim_whitespace".to_string(),
                "canonical_url".to_string(),
                "strip_tracking_params".to_string(),
                "content_address_id".to_string(),
            ],
        }
    }
}

/// Full provenance record for one item.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Provenance {
    /// Item id (content address).
    pub item_id: String,
    pub scraper_id: String,
    pub category: String,
    /// Exact URL fetched.
    pub source_url: String,
    pub fetched_at: DateTime<Utc>,
    /// Receipt this item was extracted under.
    pub receipt_id: String,
    /// blake2b-256 of the raw fetched body.
    pub content_hash: String,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub normalization: Normalization,
    /// When normalization ran (audit trail, not part of identity).
    pub normalized_at: DateTime<Utc>,
}

impl Provenance {
    pub fn from_fetch(
        item: &Item,
        receipt: &krx_core::Receipt,
        etag: Option<String>,
        last_modified: Option<String>,
    ) -> Self {
        Provenance {
            item_id: item.id.clone(),
            scraper_id: item.scraper_id.clone(),
            category: receipt.category.clone(),
            source_url: receipt.url.clone(),
            fetched_at: receipt.fetched_at,
            receipt_id: receipt.receipt_id.clone(),
            content_hash: receipt.content_hash.clone(),
            etag,
            last_modified,
            normalization: Normalization::current(),
            normalized_at: Utc::now(),
        }
    }
}

/// The reproducible unit: item + its provenance, serialized together.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProvenancedItem {
    pub item: Item,
    pub provenance: Provenance,
}

impl ProvenancedItem {
    /// Reproducibility check: the item id must equal the content-address of
    /// its canonical payload (see krx_core::Item::new). Returns false if any
    /// normalization step was skipped or altered the payload.
    pub fn verify_identity(&self) -> bool {
        let rebuilt = Item::new(
            &self.item.scraper_id,
            &self.item.title,
            &self.item.url,
            self.item.published_at,
            &self.item.summary,
            self.item.extra.clone(),
        );
        rebuilt.id == self.item.id
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use krx_core::Receipt;

    #[test]
    fn provenance_roundtrip_and_identity() {
        let item = Item::new("s1", " Title ", "https://x.com/a?utm_source=z", None, "sum", serde_json::json!({}));
        let receipt = Receipt::new("s1", "news", "https://x.com/a", Utc::now(), Some(200), b"b", 1, None, "0.1.0", true, "web");
        let p = Provenance::from_fetch(&item, &receipt, None, None);
        assert_eq!(p.item_id, item.id);
        assert_eq!(p.normalization.version, "1");
        let pi = ProvenancedItem { item, provenance: p };
        assert!(pi.verify_identity());
        // tampering breaks identity
        let mut bad = pi.clone();
        bad.item.title = "Hacked".to_string();
        assert!(!bad.verify_identity());
    }
}
