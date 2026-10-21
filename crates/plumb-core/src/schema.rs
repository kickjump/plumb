//! JSON Schemas for the contract types, so TypeScript, agents and other
//! languages read the same shapes the engine writes.

use schemars::Schema;
use schemars::schema_for;

use crate::model::Account;
use crate::model::Case;
use crate::model::Comparison;
use crate::model::Evidence;
use crate::model::RenderJob;
use crate::model::SceneSpec;
use crate::model::Verdict;

/// Every root schema with the file name it is published under in `schemas/`.
pub fn all() -> Vec<(&'static str, Schema)> {
	vec![
		("case.schema.json", schema_for!(Case)),
		("account.schema.json", schema_for!(Account)),
		("verdict.schema.json", schema_for!(Verdict)),
		("comparison.schema.json", schema_for!(Comparison)),
		("evidence.schema.json", schema_for!(Evidence)),
		("scene-spec.schema.json", schema_for!(SceneSpec)),
		("render-job.schema.json", schema_for!(RenderJob)),
	]
}

/// A schema as the exact text written to disk: pretty JSON with a trailing newline.
///
/// # Panics
///
/// Never in practice: a generated schema is plain JSON values, which always serialise.
pub fn to_file_text(schema: &Schema) -> String {
	let mut text = serde_json::to_string_pretty(schema).expect("a schema always serialises");
	text.push('\n');
	text
}
