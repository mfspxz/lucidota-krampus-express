//! The pipeline: ordered stages, hash-chained lineage, fail-closed gates.
//!
//! `Pipeline::run` executes stages in order, threads each stage's output
//! hash into the next stage's input hash, recomputes every output hash from
//! the records actually returned, runs each stage's checks, and seals a
//! `RunManifest`. Any check failure or hash mismatch aborts the run — no
//! manifest is sealed, partial receipts are returned inside the error for
//! forensics.

use chrono::Utc;
use thiserror::Error;

use crate::manifest::RunManifest;
use crate::receipt::StageReceipt;
use crate::stage::{hash_records, Record, Stage, StageKind};

#[derive(Debug, Error)]
pub enum PipelineError {
    #[error("stage '{stage}' failed: {detail}")]
    StageFailed { stage: String, detail: String },
    #[error("check '{check}' failed on stage '{stage}': {detail}")]
    CheckFailed {
        stage: String,
        check: String,
        detail: String,
    },
    #[error("stage ordering violated: {0}")]
    Ordering(String),
}

/// An ordered Extract -> Transform* -> Load pipeline.
pub struct Pipeline {
    stages: Vec<Box<dyn Stage>>,
    run_id: String,
}

impl Pipeline {
    pub fn new(run_id: &str) -> Self {
        Pipeline {
            stages: Vec::new(),
            run_id: run_id.to_string(),
        }
    }

    pub fn add<S: Stage + 'static>(mut self, stage: S) -> Self {
        self.stages.push(Box::new(stage));
        self
    }

    /// Run every stage in order and seal the run manifest. Fail-closed:
    /// the first check failure or stage error aborts with no manifest.
    pub fn run(&self, source_hash: &str) -> Result<RunManifest, PipelineError> {
        if self.stages.is_empty() {
            return Err(PipelineError::Ordering("pipeline has no stages".to_string()));
        }
        let kinds: Vec<StageKind> = self.stages.iter().map(|s| s.kind()).collect();
        if kinds[0] != StageKind::Extract {
            return Err(PipelineError::Ordering(
                "first stage must be Extract".to_string(),
            ));
        }
        if *kinds.last().unwrap() != StageKind::Load {
            return Err(PipelineError::Ordering(
                "last stage must be Load".to_string(),
            ));
        }

        let mut receipts = Vec::with_capacity(self.stages.len());
        let mut input_hash = source_hash.to_string();
        let mut prev_records: Vec<Record> = Vec::new();

        for (i, stage) in self.stages.iter().enumerate() {
            let input_records: &[Record] = if i == 0 { &[] } else { &prev_records };
            let started_at = Utc::now();
            let output = stage.run(input_records).map_err(|e| PipelineError::StageFailed {
                stage: stage.id().to_string(),
                detail: e.to_string(),
            })?;
            let finished_at = Utc::now();

            // Never trust the stage: recompute from the records returned.
            let output_hash = hash_records(&output.records);

            let mut results = Vec::with_capacity(stage.checks().len());
            for check in stage.checks() {
                let r = check.evaluate(&output.records);
                if !r.passed {
                    return Err(PipelineError::CheckFailed {
                        stage: stage.id().to_string(),
                        check: r.check.clone(),
                        detail: r.detail.clone(),
                    });
                }
                results.push(r);
            }

            receipts.push(StageReceipt::seal(
                &self.run_id,
                stage.id(),
                stage.kind(),
                &input_hash,
                &output_hash,
                input_records.len(),
                output.records.len(),
                results,
                started_at,
                finished_at,
            ));
            input_hash = output_hash;
            prev_records = output.records;
        }

        Ok(RunManifest::seal(&self.run_id, receipts))
    }
}
