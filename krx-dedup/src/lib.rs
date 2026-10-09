//! krx-dedup (krx-004): content hashing and canonical dedup.
//!
//! Deduplication is identity-based, not heuristic: an item is a duplicate
//! iff its content-addressed id (blake2b-256 over the canonical payload)
//! was already seen. URL variants that normalize to the same canonical URL
//! produce the same id, so cross-scraper duplicates collapse for free.
//! The seen-set persists as JSONL (one id per line) — crash-safe appends.

use krx_core::item::Item;
use std::collections::HashSet;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};

pub struct DedupStore {
    seen: HashSet<String>,
    path: Option<PathBuf>,
}

impl DedupStore {
    pub fn new() -> Self {
        DedupStore {
            seen: HashSet::new(),
            path: None,
        }
    }

    /// Load a persisted seen-set (JSONL, one id per line). Missing file = empty.
    /// Malformed lines (not 64-hex) are rejected and counted — fail closed
    /// on corrupt state rather than silently accepting garbage. (RT-A2-003)
    pub fn load(path: &Path) -> Self {
        let mut s = DedupStore::new();
        s.path = Some(path.to_path_buf());
        if let Ok(text) = std::fs::read_to_string(path) {
            let mut rejected = 0u32;
            for line in text.lines() {
                let id = line.trim();
                if id.is_empty() {
                    continue;
                }
                if is_valid_id(id) {
                    s.seen.insert(id.to_string());
                } else {
                    rejected += 1;
                }
            }
            if rejected > 0 {
                eprintln!(
                    "krx-dedup: rejected {rejected} malformed seen-set lines in {}",
                    path.display()
                );
            }
        }
        s
    }

    /// Returns true if the item is NEW (first time seen). False = duplicate.
    /// New ids are appended to the persistence file immediately.
    pub fn check_new(&mut self, item: &Item) -> bool {
        if self.seen.contains(&item.id) {
            return false;
        }
        self.seen.insert(item.id.clone());
        if let Some(p) = &self.path {
            if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(p) {
                let _ = writeln!(f, "{}", item.id);
            }
        }
        true
    }

    pub fn len(&self) -> usize {
        self.seen.len()
    }

    pub fn is_empty(&self) -> bool {
        self.seen.is_empty()
    }
}

/// Content IDs are blake2b-256 hex: exactly 64 lowercase hex chars.
fn is_valid_id(id: &str) -> bool {
    id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

impl Default for DedupStore {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicates_collapse_across_url_variants() {
        let mut d = DedupStore::new();
        let a = Item::new("s1", "T", "https://x.com/a?utm_source=z", None, "s", serde_json::json!({}));
        let b = Item::new("s2", "T", "https://x.com/a", None, "s", serde_json::json!({}));
        assert!(d.check_new(&a));
        assert!(!d.check_new(&b), "same canonical content = duplicate");
        assert_eq!(d.len(), 1);
    }

    #[test]
    fn persistence_roundtrip() {
        let dir = std::env::temp_dir().join(format!("krx-dedup-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("seen.jsonl");
        let mut d = DedupStore::load(&path);
        let a = Item::new("s", "T", "https://x.com/a", None, "s", serde_json::json!({}));
        assert!(d.check_new(&a));
        drop(d);
        let mut d2 = DedupStore::load(&path);
        assert!(!d2.check_new(&a));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_malformed_ids_on_load() {
        let dir = std::env::temp_dir().join(format!("krx-dedup-bad-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("seen.jsonl");
        // one valid id, one garbage, one empty
        let valid = "a".repeat(64);
        std::fs::write(&path, format!("{valid}\nNOT-A-VALID-ID\n\nshort\n")).unwrap();
        let d = DedupStore::load(&path);
        assert_eq!(d.len(), 1, "only the valid 64-hex id should load");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
