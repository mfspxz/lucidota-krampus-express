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
        };
        r.receipt_id = r.payload_hash();
        r
    }

    /// Deterministic hash of the receipt payload (id excluded).
    fn payload_hash(&self) -> String {
        let payload = serde_json::json!({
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
}
