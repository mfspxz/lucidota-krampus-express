//! Per-stage run receipts: tamper-evident, hash-chained stage-to-stage.
//!
//! A receipt binds one stage execution: what went in (input hash), what came
//! out (output hash, recomputed by the pipeline — never claimed by the
//! stage), row counts, check results, and timing. `receipt_id` is the
//! blake2b-256 of the canonical receipt payload, so any edit breaks
//! `verify()`. Same conventions as `krx_core::receipt`.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::checks::CheckResult;
use crate::stage::StageKind;

/// Bump when the receipt schema changes; old receipts stay interpretable
/// because the version is recorded.
pub const ETL_PIPELINE_VERSION: &str = "1";

/// One receipt per stage execution. Never edited after sealing.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StageReceipt {
    /// blake2b-256 of the canonical receipt payload (everything except this
    /// field).
    pub receipt_id: String,
    pub run_id: String,
    pub stage_id: String,
    pub stage_kind: String,
    /// Hash-chain link: the previous stage's output hash. The pipeline
    /// threads output_hash -> input_hash, so lineage is structural — a stage
    /// cannot claim inputs it was never given.
    pub input_hash: String,
    /// Recomputed by the pipeline from the records the stage returned.
    pub output_hash: String,
    pub records_in: usize,
    pub records_out: usize,
    pub checks: Vec<CheckResult>,
    pub started_at: DateTime<Utc>,
    pub finished_at: DateTime<Utc>,
}

impl StageReceipt {
    #[allow(clippy::too_many_arguments)]
    pub fn seal(
        run_id: &str,
        stage_id: &str,
        kind: StageKind,
        input_hash: &str,
        output_hash: &str,
        records_in: usize,
        records_out: usize,
        checks: Vec<CheckResult>,
        started_at: DateTime<Utc>,
        finished_at: DateTime<Utc>,
    ) -> Self {
        let mut r = StageReceipt {
            receipt_id: String::new(),
            run_id: run_id.to_string(),
            stage_id: stage_id.to_string(),
            stage_kind: format!("{kind:?}"),
            input_hash: input_hash.to_string(),
            output_hash: output_hash.to_string(),
            records_in,
            records_out,
            checks,
            started_at,
            finished_at,
        };
        r.receipt_id = r.canonical_hash();
        r
    }

    fn canonical_hash(&self) -> String {
        let v = serde_json::json!({
            "run_id": self.run_id,
            "stage_id": self.stage_id,
            "stage_kind": self.stage_kind,
            "input_hash": self.input_hash,
            "output_hash": self.output_hash,
            "records_in": self.records_in,
            "records_out": self.records_out,
            "checks": self.checks,
            "started_at": self.started_at.to_rfc3339(),
            "finished_at": self.finished_at.to_rfc3339(),
        });
        krx_core::receipt::content_hash(v.to_string().as_bytes())
    }

    /// Recompute the receipt id from the sealed fields. False means the
    /// receipt was edited after sealing.
    pub fn verify(&self) -> bool {
        self.canonical_hash() == self.receipt_id
    }
}
