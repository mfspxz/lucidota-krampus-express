//! Receipts: one JSONL receipt per fetch. Append-only, content-addressed.
//!
//! A receipt is the atomic unit of evidence in Krampus Express: it binds the
//! scraper id, URL, fetched bytes (via blake2b-256), HTTP status, timing, and
//! any error into a single tamper-evident record. Deterministic except for
//! the fetched-at timestamp and network timing.

use blake2::{Blake2b512, Digest};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::fmt::Write as _;

/// One receipt per fetch. Never edited after creation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Receipt {
    /// blake2b-256 of the canonical receipt payload (everything except this field).
    pub receipt_id: String,
    /// Hash chain link: receipt_id of the previous receipt in the writer's
    /// sequence. None for the first receipt or unchained contexts (tests).
    /// Part of the hashed payload — tampering with the chain breaks verify().
    pub prev_receipt_id: Option<String>,
    pub scraper_id: String,
    pub category: String,
    pub url: String,
    pub fetched_at: DateTime<Utc>,
    pub status_code: Option<u16>,
    pub bytes: usize,
    /// blake2b-256 hex of the raw response body.
    pub content_hash: String,
    pub duration_ms: u64,
    pub error: Option<String>,
    pub framework_version: String,
    pub robots_allowed: bool,
    /// Permission basis for this fetch: "web" or "public_api:<terms_url>".
    pub access_basis: String,
    /// How many HTTP attempts were made (1 = no retry). Retries happen only
    /// for transport errors, never for HTTP error statuses.
    #[serde(default = "default_attempts")]
    pub attempts: u32,
}

fn default_attempts() -> u32 {
    1
}

impl Receipt {
    /// Build a receipt; the id is derived deterministically from the payload.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        scraper_id: &str,
        category: &str,
        url: &str,
        fetched_at: DateTime<Utc>,
        status_code: Option<u16>,
        body: &[u8],
        duration_ms: u64,
        error: Option<String>,
        framework_version: &str,
        robots_allowed: bool,
        access_basis: &str,
    ) -> Self {
        let content_hash = hex_of(body);
        let mut r = Receipt {
            receipt_id: String::new(),
            prev_receipt_id: None,
            scraper_id: scraper_id.to_string(),
            category: category.to_string(),
            url: url.to_string(),
            fetched_at,
            status_code,
            bytes: body.len(),
            content_hash,
            duration_ms,
            error,
            framework_version: framework_version.to_string(),
            robots_allowed,
            access_basis: access_basis.to_string(),
            attempts: 1,
        };
        r.receipt_id = r.payload_hash();
        r
    }

    /// Record how many HTTP attempts were made. Operational metadata only —
    /// not part of the tamper-evident payload hash (the core fetch evidence
    /// is unchanged by retry count).
    pub fn set_attempts(&mut self, n: u32) {
        self.attempts = n.max(1);
    }

    /// Deterministic hash of the receipt payload (id excluded).
    fn payload_hash(&self) -> String {
        let payload = serde_json::json!({
            "prev_receipt_id": self.prev_receipt_id,
            "scraper_id": self.scraper_id,
            "category": self.category,
            "url": self.url,
            "fetched_at": self.fetched_at.to_rfc3339(),
            "status_code": self.status_code,
            "bytes": self.bytes,
            "content_hash": self.content_hash,
            "duration_ms": self.duration_ms,
            "error": self.error,
            "framework_version": self.framework_version,
            "robots_allowed": self.robots_allowed,
            "access_basis": self.access_basis,
        });
        hex_of(payload.to_string().as_bytes())
    }

    /// Verify the receipt id matches the payload. Returns false on any drift.
    pub fn verify(&self) -> bool {
        self.receipt_id == self.payload_hash()
    }

    /// Chain this receipt after `prev`: sets prev_receipt_id and recomputes
    /// the id. Consumes self (builder pattern) so existing `Receipt::new`
    /// call sites don't break.
    pub fn with_prev(mut self, prev_receipt_id: &str) -> Self {
        self.prev_receipt_id = Some(prev_receipt_id.to_string());
        self.receipt_id = self.payload_hash();
        self
    }
}

/// Verify a receipt sequence: every receipt must verify individually, and
/// each receipt's prev_receipt_id must match the previous receipt's id.
/// The first receipt may have prev_receipt_id == None (genesis).
/// Returns Ok(()) on a valid chain, Err(describing the break) otherwise.
pub fn verify_chain(receipts: &[Receipt]) -> Result<(), String> {
    let mut prev_id: Option<&str> = None;
    for (i, r) in receipts.iter().enumerate() {
        if !r.verify() {
            return Err(format!("receipt {i} ({}): id does not match payload", r.receipt_id));
        }
        match (&r.prev_receipt_id, prev_id) {
            (None, None) => {} // genesis
            (Some(p), Some(prev)) if p == prev => {}
            (Some(p), None) => {
                return Err(format!(
                    "receipt {i}: links to {p} but is first in sequence"
                ))
            }
            (None, Some(_)) => {
                return Err(format!("receipt {i}: missing chain link (not genesis)"))
            }
            (Some(p), Some(prev)) => {
                return Err(format!(
                    "receipt {i}: chain break, prev={p} expected={prev}"
                ))
            }
        }
        prev_id = Some(&r.receipt_id);
    }
    Ok(())
}

fn hex_of(bytes: &[u8]) -> String {
    let mut h = Blake2b512::new();
    h.update(bytes);
    let out = h.finalize();
    // blake2b-256 = first 32 bytes of the 64-byte output
    let mut s = String::with_capacity(64);
    for b in &out[..32] {
        write!(s, "{b:02x}").expect("write to String cannot fail");
    }
    s
}

/// blake2b-256 hex digest, the shared content-addressing primitive.
pub fn content_hash(bytes: &[u8]) -> String {
    hex_of(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn receipt_roundtrip_verifies() {
        let r = Receipt::new(
            "news-test-01",
            "news",
            "https://example.com/feed",
            Utc::now(),
            Some(200),
            b"hello",
            42,
            None,
            "0.1.0",
            true,
            "web",
        );
        assert!(r.verify());
        let mut tampered = r.clone();
        tampered.bytes = 999;
        assert!(!tampered.verify());
    }

    #[test]
    fn content_hash_is_deterministic() {
        assert_eq!(content_hash(b"abc"), content_hash(b"abc"));
        assert_ne!(content_hash(b"abc"), content_hash(b"abd"));
        assert_eq!(content_hash(b"abc").len(), 64);
    }

    fn test_receipt(id: &str) -> Receipt {
        Receipt::new(id, "news", "https://example.com", Utc::now(), Some(200),
                     b"x", 1, None, "test", true, "web")
    }

    #[test]
    fn chain_verifies() {
        let r1 = test_receipt("s1");
        let r2 = test_receipt("s2").with_prev(&r1.receipt_id);
        let r3 = test_receipt("s3").with_prev(&r2.receipt_id);
        assert!(verify_chain(&[r1, r2, r3]).is_ok());
    }

    #[test]
    fn chain_detects_deletion() {
        let r1 = test_receipt("s1");
        let r2 = test_receipt("s2").with_prev(&r1.receipt_id);
        let r3 = test_receipt("s3").with_prev(&r2.receipt_id);
        // attacker deletes r2
        assert!(verify_chain(&[r1, r3]).is_err());
    }

    #[test]
    fn chain_detects_reorder() {
        let r1 = test_receipt("s1");
        let r2 = test_receipt("s2").with_prev(&r1.receipt_id);
        assert!(verify_chain(&[r2, r1]).is_err());
    }

    #[test]
    fn chain_detects_tamper() {
        let r1 = test_receipt("s1");
        let mut r2 = test_receipt("s2").with_prev(&r1.receipt_id);
        r2.bytes = 99999; // tamper after chaining
        assert!(verify_chain(&[r1, r2]).is_err());
    }
}
