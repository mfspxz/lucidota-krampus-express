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

impl Organelle for KrxExtract {
    fn manifest(&self) -> OrganelleManifest {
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

impl Organelle for KrxNormalize {
    fn manifest(&self) -> OrganelleManifest {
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

/// Register both organelles on a host. Returns the codons registered.
pub fn register_all(host: &Arc<organelle_host::Host>) -> Result<Vec<String>, String> {
    let kxe: Arc<dyn Organelle> = Arc::new(KrxExtract);
    let kxn: Arc<dyn Organelle> = Arc::new(KrxNormalize);
    host.register(kxe)
        .map_err(|e| format!("krx-extract registration failed: {e:?}"))?;
    host.register(kxn)
        .map_err(|e| format!("krx-normalize registration failed: {e:?}"))?;
    Ok(vec!["kx".to_string(), "kn".to_string()])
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
            _codon: &str,
            _op: &str,
            _input: Value,
        ) -> Result<Value, OrganelleError> {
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
        assert_eq!(codons, vec!["kx", "kn"]);
        let manifests = host.list_manifests();
        assert!(manifests.iter().any(|m| m.codon == "kx"));
        // end-to-end call through the host
        let rss = r#"<?xml version="1.0"?><rss version="2.0"><channel><title>t</title><item><title>Hi</title><link>https://e.com/1</link></item></channel></rss>"#;
        let out = host
            .call(&ctx(), "kx", "extract_feed", serde_json::json!({"scraper_id":"s","body":rss}))
            .expect("host call");
        assert_eq!(out["count"], 1);
    }
}
