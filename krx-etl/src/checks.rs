//! Fail-closed per-stage checks.
//!
//! Checks are data assertions, not text judgments: row counts, duplicate
//! ids, required fields. They run against a stage's output records; any
//! failure aborts the run before the manifest is sealed. A check that never
//! fails is a label — every check here gates.

use crate::stage::Record;
use serde::{Deserialize, Serialize};

/// A check evaluated against a stage's output records.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Check {
    /// `records_out` must fall within `[min, max]`.
    RowCountBounds { min: usize, max: usize },
    /// No two records share an id.
    NoDuplicateIds,
    /// Every record's payload must contain these top-level fields.
    RequiredFields(Vec<String>),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckResult {
    pub check: String,
    pub passed: bool,
    pub detail: String,
}

impl Check {
    pub fn name(&self) -> String {
        match self {
            Check::RowCountBounds { min, max } => format!("row_count_bounds[{min},{max}]"),
            Check::NoDuplicateIds => "no_duplicate_ids".to_string(),
            Check::RequiredFields(f) => format!("required_fields[{}]", f.join(",")),
        }
    }

    pub fn evaluate(&self, records: &[Record]) -> CheckResult {
        let (passed, detail) = match self {
            Check::RowCountBounds { min, max } => {
                let n = records.len();
                (
                    n >= *min && n <= *max,
                    format!("records_out={n} bounds=[{min},{max}]"),
                )
            }
            Check::NoDuplicateIds => {
                let mut ids: Vec<&str> = records.iter().map(|r| r.id.as_str()).collect();
                ids.sort_unstable();
                ids.dedup();
                let dupes = records.len() - ids.len();
                (dupes == 0, format!("duplicate_ids={dupes}"))
            }
            Check::RequiredFields(fields) => {
                let missing: Vec<String> = records
                    .iter()
                    .enumerate()
                    .flat_map(|(i, r)| {
                        fields
                            .iter()
                            .filter(|f| r.payload.get(f.as_str()).is_none())
                            .map(move |f| format!("record[{i}].{f}"))
                    })
                    .take(5)
                    .collect();
                (
                    missing.is_empty(),
                    if missing.is_empty() {
                        "all present".to_string()
                    } else {
                        format!("missing: {}", missing.join(", "))
                    },
                )
            }
        };
        CheckResult {
            check: self.name(),
            passed,
            detail,
        }
    }
}
