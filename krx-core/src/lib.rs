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
