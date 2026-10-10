//! krx-etl: the dream ETL pipeline.
//!
//! The same machinery as the batch-compile driver, generalized from
//! instructions to data:
//!
//! - **Typed stages** (`stage::Stage`): `Extract` -> `Transform` -> `Load`.
//!   Each stage is a deterministic function of its input records.
//! - **Sealed per-stage receipts** (`receipt::StageReceipt`): input hash,
//!   output hash, row counts, check results, timestamps. Content-addressed
//!   (blake2b-256, same as `krx_core::receipt`).
//! - **Hash-chained lineage**: the pipeline threads each stage's output hash
//!   into the next stage's input hash. Lineage is structural — a stage cannot
//!   claim inputs it was never given.
//! - **Fail-closed checks** (`checks::Check`): row-count bounds, duplicate
//!   ids, required fields. Any failure aborts the run; no manifest is sealed.
//! - **Run manifest** (`manifest::RunManifest`): the sealed top-level
//!   receipt binding every stage receipt. `verify()` re-checks the manifest
//!   hash, every receipt hash, and every chain link.
//!
//! The pipeline never trusts a stage's self-reported hash: output hashes are
//! always recomputed from the records the stage actually returned.

pub mod checks;
pub mod manifest;
pub mod pipeline;
pub mod receipt;
pub mod stage;

pub use checks::{Check, CheckResult};
pub use manifest::RunManifest;
pub use pipeline::{Pipeline, PipelineError};
pub use receipt::{StageReceipt, ETL_PIPELINE_VERSION};
pub use stage::{hash_records, Metrics, Record, Stage, StageError, StageKind, StageOutput};
