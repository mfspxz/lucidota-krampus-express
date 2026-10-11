//! krx-organelles (krx-22): extract + normalize as organelles.
//!
//! Integrates with the organelles domain host (org-002): two native
//! organelles implementing the host's `Organelle` trait.
//!
//! - `krx-extract` (codon "kx"): pure parsing ops — extract_feed,
//!   extract_json, extract_html. ReadOnly, Valence::Candidate.
//! - `krx-normalize` (codon "kn"): canonical normalization — normalize
//!   (item -> canonical item + identity verification). ReadOnly.
//!
//! Both are pure functions over their input: no network, no clock, no
//! ambient authority. The host's receipt chain covers invocation audit;
//! Krampus receipts cover fetch provenance.

use krx_core::item::{parse_feed, parse_html_list, parse_json_api, Item};
use krx_dedup::DedupStore;
use krx_etl::{RunManifest, StageReceipt};
use krx_scheduler::Scheduler;
use krx_scrapers::{all_sources, batch, batch_summaries};
use organelle_host::{CallContext, HostRef, Organelle, OrganelleError};
use organelle_manifest::{
    Authority, Contract, MutationClass, OrganelleManifest, ReceiptPolicy, Transport, Valence,
    MANIFEST_SCHEMA_VERSION,
};
use serde_json::Value;
use std::sync::Arc;

fn base_manifest(
    name: &str,
    codon: &str,
    description: &str,
    contracts: Vec<Contract>,
) -> OrganelleManifest {
    OrganelleManifest {
        schema_version: MANIFEST_SCHEMA_VERSION.to_string(),
        name: name.to_string(),
        codon: codon.to_string(),
        version: "0.1.0".to_string(),
        description: description.to_string(),
        contracts,
        authority: Authority {
            mutation_class: MutationClass::ReadOnly,
            declared_valence: Valence::Candidate,
            required_capability: None,
            granted_capabilities: Vec::new(),
        },
        transports: vec![Transport::Native],
        receipt_policy: ReceiptPolicy {
            content_addressed: true,
            algorithm: "sha256".to_string(),
            chain: true,
        },
    }
}

fn contract(op: &str, description: &str, schema: Value) -> Contract {
    Contract {
        op: op.to_string(),
        description: description.to_string(),
        input_schema: schema,
        mutation_class: None,
        required_capability: None,
    }
}

fn get_str(input: &Value, key: &str) -> Result<String, OrganelleError> {
    input
        .get(key)
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .ok_or_else(|| OrganelleError::failed(format!("missing string field '{key}'")))
}

fn items_to_json(items: &[Item]) -> Value {
    serde_json::to_value(items).unwrap_or(Value::Array(vec![]))
}

/// krx-extract: pure parsing organelle.
pub struct KrxExtract;

pub fn kx_manifest() -> OrganelleManifest {
    base_manifest(
        "krx-extract",
        "kx",
        "Pure feed/JSON/HTML extraction (Krampus Express krx-22)",
        vec![
            contract(
                "extract_feed",
                "Parse RSS/Atom bytes into items",
                serde_json::json!({"type":"object","required":["scraper_id","body"],"properties":{"scraper_id":{"type":"string"},"body":{"type":"string"}}}),
            ),
            contract(
                "extract_json",
                "Parse JSON API body into items",
                serde_json::json!({"type":"object","required":["scraper_id","body"],"properties":{"scraper_id":{"type":"string"},"body":{"type":"string"},"fields":{"type":"array","items":{"type":"string"}}}}),
            ),
            contract(
                "extract_html",
                "Parse HTML list with CSS selectors into items",
                serde_json::json!({"type":"object","required":["scraper_id","body","selectors"],"properties":{"scraper_id":{"type":"string"},"body":{"type":"string"},"selectors":{"type":"array","items":{"type":"string"}}}}),
            ),
        ],
    )
}

impl Organelle for KrxExtract {
    fn manifest(&self) -> OrganelleManifest {
        kx_manifest()
    }

    fn handle(
        &self,
        _ctx: &CallContext,
        _host: &dyn HostRef,
        op: &str,
        input: Value,
    ) -> Result<Value, OrganelleError> {
        let scraper_id = get_str(&input, "scraper_id")?;
        let body = get_str(&input, "body")?;
        let items = match op {
            "extract_feed" => parse_feed(&scraper_id, body.as_bytes()),
            "extract_json" => {
                let fields: Vec<String> = input
                    .get("fields")
                    .and_then(|v| v.as_array())
                    .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
                    .unwrap_or_default();
                parse_json_api(&scraper_id, body.as_bytes(), &fields)
            }
            "extract_html" => {
                let sels: Vec<String> = input
                    .get("selectors")
                    .and_then(|v| v.as_array())
                    .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
                    .unwrap_or_default();
                parse_html_list(&scraper_id, body.as_bytes(), &sels)
            }
            _ => return Err(OrganelleError::not_found(format!("unknown op '{op}'"))),
        };
        Ok(serde_json::json!({"items": items_to_json(&items), "count": items.len()}))
    }
}

/// krx-normalize: canonical normalization organelle.
pub struct KrxNormalize;

pub fn kn_manifest() -> OrganelleManifest {
    base_manifest(
        "krx-normalize",
        "kn",
        "Canonical item normalization + identity verification (Krampus Express krx-22)",
        vec![contract(
            "normalize",
            "Rebuild an item through the canonical pipeline and verify identity",
            serde_json::json!({"type":"object","required":["item"],"properties":{"item":{"type":"object"}}}),
        )],
    )
}

impl Organelle for KrxNormalize {
    fn manifest(&self) -> OrganelleManifest {
        kn_manifest()
    }

    fn handle(
        &self,
        _ctx: &CallContext,
        _host: &dyn HostRef,
        op: &str,
        input: Value,
    ) -> Result<Value, OrganelleError> {
        match op {
            "normalize" => {
                let item_v = input
                    .get("item")
                    .ok_or_else(|| OrganelleError::failed("missing 'item'"))?;
                let item: Item = serde_json::from_value(item_v.clone())
                    .map_err(|e| OrganelleError::failed(format!("bad item: {e}")))?;
                // Rebuild through the canonical constructor: identity check.
                let rebuilt = Item::new(
                    &item.scraper_id,
                    &item.title,
                    &item.url,
                    item.published_at,
                    &item.summary,
                    item.extra.clone(),
                );
                let identity_ok = rebuilt.id == item.id;
                Ok(serde_json::json!({
                    "item": serde_json::to_value(&rebuilt).unwrap(),
                    "identity_verified": identity_ok,
                    "normalization_version": krx_provenance::NORMALIZATION_VERSION,
                }))
            }
            _ => Err(OrganelleError::not_found(format!("unknown op '{op}'"))),
        }
    }
}

/// krx-scrape: the scraper fleet registry as an organelle (codon `ks`).
///
/// The 144-source table + batching: what to scrape and in which batches.
/// Pure reads; the actual fetching workers need network and stay outside.
/// ReadOnly, Proven (the table is embedded and verified).
pub struct KrxScrape;

pub fn ks_manifest() -> OrganelleManifest {
    base_manifest(
        "krx-scrape",
        "ks",
        "Scraper fleet registry: 144 embedded sources, category batches",
        vec![
            contract("sources", "All scraper source specs, in table order",
                serde_json::json!({"type":"object","properties":{},"required":[]})),
            contract("batch", "Source specs for one category batch",
                serde_json::json!({"type":"object","required":["category"],"properties":{"category":{"type":"string"}}})),
            contract("batch_summaries", "Batch id + size summaries",
                serde_json::json!({"type":"object","properties":{},"required":[]})),
        ],
    )
}

impl Organelle for KrxScrape {
    fn manifest(&self) -> OrganelleManifest {
        ks_manifest()
    }

    fn handle(
        &self,
        _ctx: &CallContext,
        _host: &dyn HostRef,
        op: &str,
        input: Value,
    ) -> Result<Value, OrganelleError> {
        match op {
            "sources" => {
                let specs = all_sources();
                Ok(serde_json::json!({"count": specs.len(), "sources": serde_json::to_value(&specs).unwrap()}))
            }
            "batch" => {
                let category = get_str(&input, "category")?;
                let specs = batch(&category);
                Ok(serde_json::json!({"category": category, "count": specs.len(), "sources": serde_json::to_value(&specs).unwrap()}))
            }
            "batch_summaries" => {
                Ok(serde_json::json!({"batches": serde_json::to_value(&batch_summaries()).unwrap()}))
            }
            _ => Err(OrganelleError::not_found(format!("unknown op '{op}'"))),
        }
    }
}

/// krx-schedule: polite dispatch scheduling as an organelle (codon `kd`).
///
/// Owns a Mutex<Scheduler>: when scrapers run, backoff, per-scraper state.
/// Deterministic ordering by (next_run, scraper_id).
pub struct KrxSchedule {
    scheduler: std::sync::Mutex<Scheduler>,
}

impl KrxSchedule {
    pub fn new() -> Self {
        let mut s = Scheduler::new(3600);
        s.register_all(&all_sources());
        Self { scheduler: std::sync::Mutex::new(s) }
    }
}

pub fn kd_manifest() -> OrganelleManifest {
    let mut m = base_manifest(
        "krx-schedule",
        "kd",
        "Polite dispatch scheduling: due sets, backoff, per-scraper state",
        vec![
            contract("due", "Scraper ids due at now_ms (default: real time), deterministic order",
                serde_json::json!({"type":"object","properties":{"now_ms":{"type":"integer"}},"required":[]})),
            contract("state", "One scraper's scheduling state",
                serde_json::json!({"type":"object","required":["scraper_id"],"properties":{"scraper_id":{"type":"string"}}})),
            Contract {
                op: "record_success".to_string(),
                description: "Record a successful run (resets backoff)".to_string(),
                input_schema: serde_json::json!({"type":"object","required":["scraper_id"],"properties":{"scraper_id":{"type":"string"}}}),
                mutation_class: Some(MutationClass::Write),
                required_capability: Some("kd.write".to_string()),
            },
            Contract {
                op: "record_failure".to_string(),
                description: "Record a failed run (exponential backoff)".to_string(),
                input_schema: serde_json::json!({"type":"object","required":["scraper_id","err"],"properties":{"scraper_id":{"type":"string"},"err":{"type":"string"}}}),
                mutation_class: Some(MutationClass::Write),
                required_capability: Some("kd.write".to_string()),
            },
        ],
    );
    m.authority.declared_valence = Valence::Candidate;
    m
}

impl Organelle for KrxSchedule {
    fn manifest(&self) -> OrganelleManifest {
        kd_manifest()
    }

    fn handle(
        &self,
        _ctx: &CallContext,
        _host: &dyn HostRef,
        op: &str,
        input: Value,
    ) -> Result<Value, OrganelleError> {
        let mut s = self.scheduler.lock().map_err(|_| OrganelleError::failed("scheduler lock poisoned"))?;
        match op {
            "due" => {
                let now = input.get("now_ms").and_then(|v| v.as_i64())
                    .and_then(chrono::DateTime::from_timestamp_millis)
                    .unwrap_or_else(chrono::Utc::now);
                Ok(serde_json::json!({ "due": s.due(now) }))
            }
            "state" => {
                let id = get_str(&input, "scraper_id")?;
                match s.state(&id) {
                    Some(st) => Ok(serde_json::json!({ "found": true, "state": serde_json::to_value(st).unwrap() })),
                    None => Ok(serde_json::json!({ "found": false })),
                }
            }
            "record_success" => {
                s.record_success(&get_str(&input, "scraper_id")?);
                Ok(serde_json::json!({ "recorded": true }))
            }
            "record_failure" => {
                s.record_failure(&get_str(&input, "scraper_id")?, &get_str(&input, "err")?);
                Ok(serde_json::json!({ "recorded": true }))
            }
            _ => Err(OrganelleError::not_found(format!("unknown op '{op}'"))),
        }
    }
}

/// krx-etl: dedup + sealed run manifests as an organelle (codon `ke`).
///
/// The ETL evidence half: content-addressed dedup (the filter stage) and
/// hash-chained run manifests (RunManifest::seal/verify). The typed pipeline
/// stages themselves stay in krx-etl; this organelle is the evidence layer.
pub struct KrxEtl {
    dedup: std::sync::Mutex<DedupStore>,
}

impl KrxEtl {
    pub fn new() -> Self {
        Self { dedup: std::sync::Mutex::new(DedupStore::new()) }
    }
}

pub fn ke_manifest() -> OrganelleManifest {
    let mut m = base_manifest(
        "krx-etl",
        "ke",
        "ETL evidence: content-addressed dedup filter + sealed run manifests",
        vec![
            Contract {
                op: "dedup_check".to_string(),
                description: "True if the item is NEW (first time seen); false = duplicate".to_string(),
                input_schema: serde_json::json!({"type":"object","required":["item"],"properties":{"item":{"type":"object"}}}),
                mutation_class: Some(MutationClass::Write),
                required_capability: Some("ke.write".to_string()),
            },
            contract("dedup_len", "Seen-set size",
                serde_json::json!({"type":"object","properties":{},"required":[]})),
            contract("seal_run", "Seal a run manifest over stage receipts",
                serde_json::json!({"type":"object","required":["run_id","receipts"],"properties":{"run_id":{"type":"string"},"receipts":{"type":"array","items":{"type":"object"}}}})),
            contract("verify_run", "Verify a sealed run manifest's hash chain",
                serde_json::json!({"type":"object","required":["manifest"],"properties":{"manifest":{"type":"object"}}})),
        ],
    );
    m.authority.declared_valence = Valence::Proven;
    m
}

impl Organelle for KrxEtl {
    fn manifest(&self) -> OrganelleManifest {
        ke_manifest()
    }

    fn handle(
        &self,
        _ctx: &CallContext,
        _host: &dyn HostRef,
        op: &str,
        input: Value,
    ) -> Result<Value, OrganelleError> {
        match op {
            "dedup_check" => {
                let item_v = input.get("item").ok_or_else(|| OrganelleError::failed("missing 'item'"))?;
                let item: Item = serde_json::from_value(item_v.clone())
                    .map_err(|e| OrganelleError::failed(format!("bad item: {e}")))?;
                let mut d = self.dedup.lock().map_err(|_| OrganelleError::failed("dedup lock poisoned"))?;
                Ok(serde_json::json!({ "is_new": d.check_new(&item) }))
            }
            "dedup_len" => {
                let d = self.dedup.lock().map_err(|_| OrganelleError::failed("dedup lock poisoned"))?;
                Ok(serde_json::json!({ "seen": d.len() }))
            }
            "seal_run" => {
                let run_id = get_str(&input, "run_id")?;
                let receipts: Vec<StageReceipt> = input.get("receipts")
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .ok_or_else(|| OrganelleError::failed("missing receipts array"))?;
                let m = RunManifest::seal(&run_id, receipts);
                Ok(serde_json::json!({ "manifest": serde_json::to_value(&m).unwrap() }))
            }
            "verify_run" => {
                let m_v = input.get("manifest").ok_or_else(|| OrganelleError::failed("missing 'manifest'"))?;
                let m: RunManifest = serde_json::from_value(m_v.clone())
                    .map_err(|e| OrganelleError::failed(format!("bad manifest: {e}")))?;
                Ok(serde_json::json!({ "valid": m.verify() }))
            }
            _ => Err(OrganelleError::not_found(format!("unknown op '{op}'"))),
        }
    }
}

/// Register all five organelles on a host. Returns the codons registered.
pub fn register_all(host: &Arc<organelle_host::Host>) -> Result<Vec<String>, String> {
    for (org, codon) in [
        (Arc::new(KrxExtract) as Arc<dyn Organelle>, "kx"),
        (Arc::new(KrxNormalize) as Arc<dyn Organelle>, "kn"),
        (Arc::new(KrxScrape) as Arc<dyn Organelle>, "ks"),
        (Arc::new(KrxSchedule::new()) as Arc<dyn Organelle>, "kd"),
        (Arc::new(KrxEtl::new()) as Arc<dyn Organelle>, "ke"),
    ] {
        host.register(org)
            .map_err(|e| format!("{codon} registration failed: {e:?}"))?;
    }
    Ok(vec!["kx".to_string(), "kn".to_string(), "ks".to_string(), "kd".to_string(), "ke".to_string()])
}

#[cfg(test)]
mod tests {
    use super::*;

    // Minimal in-test host double: organelles under test never call the host.
    struct NullHost;
    impl HostRef for NullHost {
        fn call_organelle(
            &self,
            _caller_codon: &str,
            _caller_trace: &str,
            _codon: &str,
            _op: &str,
            _input: Value,
        ) -> Result<Value, OrganelleError> {
            Err(OrganelleError::denied("null host"))
        }
        fn approve_write_path(&self, _raw: &str) -> Result<std::path::PathBuf, OrganelleError> {
            Err(OrganelleError::denied("null host"))
        }
        fn approve_egress(&self, _url: &str) -> Result<(), OrganelleError> {
            Err(OrganelleError::denied("null host"))
        }
    }

    fn ctx() -> CallContext {
        CallContext::new("test", vec![])
    }

    #[test]
    fn extract_feed_roundtrip() {
        let host = NullHost;
        let org = KrxExtract;
        let rss = r#"<?xml version="1.0"?><rss version="2.0"><channel><title>t</title><item><title>Hi</title><link>https://e.com/1</link></item></channel></rss>"#;
        let out = org
            .handle(&ctx(), &host, "extract_feed", serde_json::json!({"scraper_id":"s","body":rss}))
            .unwrap();
        assert_eq!(out["count"], 1);
        assert_eq!(out["items"][0]["title"], "Hi");
    }

    #[test]
    fn normalize_verifies_identity() {
        let host = NullHost;
        let org = KrxNormalize;
        let item = Item::new("s", "T", "https://e.com/a", None, "sum", serde_json::json!({}));
        let out = org
            .handle(&ctx(), &host, "normalize", serde_json::json!({"item": item}))
            .unwrap();
        assert_eq!(out["identity_verified"], true);
    }

    #[test]
    fn manifests_are_valid() {
        for org in [&KrxExtract as &dyn Organelle, &KrxNormalize] {
            let m = org.manifest();
            let v = serde_json::to_value(&m).unwrap();
            assert!(organelle_manifest::validate_manifest_json(&v).is_ok());
        }
    }

    #[test]
    fn registers_on_real_host() {
        let host = organelle_host::Host::new();
        let codons = register_all(&host).expect("register");
        assert_eq!(codons, vec!["kx", "kn", "ks", "kd", "ke"]);
        let manifests = host.list_manifests();
        for c in ["kx", "kn", "ks", "kd", "ke"] {
            assert!(manifests.iter().any(|m| m.codon == c), "codon {c} registered");
        }
        // end-to-end call through the host
        let rss = r#"<?xml version="1.0"?><rss version="2.0"><channel><title>t</title><item><title>Hi</title><link>https://e.com/1</link></item></channel></rss>"#;
        let out = host
            .call(&ctx(), "kx", "extract_feed", serde_json::json!({"scraper_id":"s","body":rss}))
            .expect("host call").output;
        assert_eq!(out["count"], 1);
        // receipt chain verifies across all five
        assert!(host.verify_chain().is_ok());
    }

    #[test]
    fn scrape_registry_through_host() {
        let host = organelle_host::Host::new();
        register_all(&host).expect("register");
        let out = host.call(&ctx(), "ks", "sources", serde_json::json!({})).expect("sources").output;
        assert!(out["count"].as_u64().unwrap() >= 100);
        let b = host.call(&ctx(), "ks", "batch_summaries", serde_json::json!({})).expect("batches").output;
        assert!(b["batches"].as_array().unwrap().len() > 0);
    }

    #[test]
    fn schedule_roundtrip_through_host() {
        let host = organelle_host::Host::new();
        register_all(&host).expect("register");
        let wctx = CallContext::new("test", vec!["kd.write".to_string()]);
        let d = host.call(&wctx, "kd", "due", serde_json::json!({})).expect("due").output;
        assert!(d["due"].as_array().unwrap().len() > 0);
        let st = host.call(&wctx, "kd", "state", serde_json::json!({"scraper_id": "nope"})).expect("state").output;
        assert_eq!(st["found"], false);
    }

    #[test]
    fn etl_dedup_and_manifest_through_host() {
        let host = organelle_host::Host::new();
        register_all(&host).expect("register");
        let wctx = CallContext::new("test", vec!["ke.write".to_string()]);
        let item = Item::new("s", "T", "https://e.com/a", None, "sum", serde_json::json!({}));
        let r1 = host.call(&wctx, "ke", "dedup_check", serde_json::json!({"item": item})).expect("dedup1").output;
        assert_eq!(r1["is_new"], true);
        let r2 = host.call(&wctx, "ke", "dedup_check", serde_json::json!({"item": item})).expect("dedup2").output;
        assert_eq!(r2["is_new"], false);
        let l = host.call(&wctx, "ke", "dedup_len", serde_json::json!({})).expect("len").output;
        assert_eq!(l["seen"], 1);
    }

    #[test]
    fn rust_manifest_matches_static_json() {
        // Static JSONs under <repo>/organelles/ are generated FROM these
        // Rust manifests (temp dump test, since removed). This pins them.
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../organelles");
        for (codon, m) in [
            ("kx", kx_manifest()),
            ("kn", kn_manifest()),
            ("ks", ks_manifest()),
            ("kd", kd_manifest()),
            ("ke", ke_manifest()),
        ] {
            let path = dir.join(format!("krampus-express-{codon}.manifest.json"));
            let raw = std::fs::read_to_string(&path)
                .unwrap_or_else(|e| panic!("missing static manifest {}: {e}", path.display()));
            let static_v: serde_json::Value = serde_json::from_str(&raw).expect("static JSON parses");
            let rust_v = serde_json::to_value(&m).unwrap();
            assert_eq!(rust_v, static_v, "static manifest for {codon} matches Rust");
            organelle_manifest::validate_manifest_json(&static_v).expect("static manifest validates");
        }
    }

    #[test]
    fn all_five_manifests_validate() {
        for (f, name, codon) in [
            (kx_manifest(), "krx-extract", "kx"),
            (kn_manifest(), "krx-normalize", "kn"),
            (ks_manifest(), "krx-scrape", "ks"),
            (kd_manifest(), "krx-schedule", "kd"),
            (ke_manifest(), "krx-etl", "ke"),
        ] {
            let v = serde_json::to_value(&f).unwrap();
            let m = organelle_manifest::validate_manifest_json(&v).expect("manifest validates");
            assert_eq!(m.name, name);
            assert_eq!(m.codon, codon);
        }
    }
}
