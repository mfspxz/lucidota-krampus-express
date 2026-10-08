//! krx-core — Krampus Express scraper framework core (krx-001).
//!
//! Deterministic extraction framework: every fetch emits a signed receipt,
//! politeness is enforced (robots.txt, per-host rate limits, backoff),
//! and parsers are pure functions over fetched bytes.

pub mod client;
pub mod item;
pub mod politeness;
pub mod receipt;
pub mod source;

pub use client::KrampusClient;
pub use item::Item;
pub use politeness::{Politeness, RobotsDecision};
pub use receipt::Receipt;
pub use source::{ParserKind, SourceSpec};

/// Version of the framework; embedded in every receipt for reproducibility.
pub const FRAMEWORK_VERSION: &str = "0.1.0";

/// Honest identification string sent as User-Agent on every request.
pub const USER_AGENT: &str = "KrampusExpress/0.1 (+https://cutecity.cc)";
