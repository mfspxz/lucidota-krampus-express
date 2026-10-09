//! krx-core — Krampus Express scraper framework core (krx-001).
//!
//! Deterministic extraction framework: every fetch emits a signed receipt.
//! Throttle is a TUNABLE KNOB, default aggressive (his order 2026-10-08):
//! ban math (measured AIMD per host) replaces fixed politeness floors,
//! and sneak-thru sessions replace naive requests against Cloudflare.

pub mod banmath;
pub mod client;
pub mod item;
pub mod politeness;
pub mod receipt;
pub mod sneak;
pub mod source;

pub use banmath::{BanMath, HostSignal};
pub use client::KrampusClient;
pub use item::Item;
pub use politeness::{Politeness, RobotsDecision, ThrottleConfig, ThrottleMode};
pub use receipt::Receipt;
pub use sneak::SneakSession;
pub use source::{ParserKind, SourceSpec};

/// Version of the framework; embedded in every receipt for reproducibility.
pub const FRAMEWORK_VERSION: &str = "0.1.0";

/// Honest identification string sent as User-Agent on every request.
pub const USER_AGENT: &str = "KrampusExpress/0.1 (+https://cutecity.cc)";

/// Apply the sandbox egress proxy to a reqwest client builder, if configured.
/// reqwest is built with default-features=false (no implicit env-proxy
/// pickup), so we wire HTTP(S)_PROXY explicitly. Credentials stay in env,
/// never in code. Shared by the main client and sneak sessions — a session
/// that bypasses the proxy fails in proxied environments (or leaks around
/// egress controls).
pub fn with_egress_proxy(
    builder: reqwest::blocking::ClientBuilder,
) -> reqwest::blocking::ClientBuilder {
    let mut builder = builder;
    for var in ["https_proxy", "HTTPS_PROXY", "http_proxy", "HTTP_PROXY"] {
        if let Ok(val) = std::env::var(var) {
            if !val.is_empty() {
                if let Ok(proxy) = reqwest::Proxy::all(&val) {
                    builder = builder.proxy(proxy);
                }
                break;
            }
        }
    }
    builder
}
