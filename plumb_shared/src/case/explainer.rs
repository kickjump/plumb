//! The case renderer policy used for admission and playback.

use leptoskit_agent_ui::AgentUi;
use leptoskit_agent_ui::Limits;

use super::CaseDocument;
use super::validate_sections::MAX_EXPLAINER_BYTES;
use crate::validation::InvalidField;
use crate::validation::Result;

/// A fresh renderer for a case explainer, with only local document state.
pub fn case_explainer_renderer() -> AgentUi {
	AgentUi::new().limits(Limits {
		max_source_bytes: MAX_EXPLAINER_BYTES,
		..Limits::default()
	})
}

impl CaseDocument {
	/// Checks each explainer with the same renderer that plays it.
	///
	/// # Errors
	///
	/// Returns the renderer's first diagnostic or refuses a partial document.
	pub fn validate_explainer_rendering(&self) -> Result {
		for (index, explainer) in self.explainers.iter().enumerate() {
			let rendered = case_explainer_renderer().render(&explainer.body);
			if rendered.partial {
				return Err(InvalidField::new(
					format!("explainers[{index}].body"),
					"renderer only accepted a partial document",
				));
			}
			if let Some(diagnostic) = rendered.diagnostics.first() {
				return Err(InvalidField::new(
					format!("explainers[{index}].body"),
					diagnostic.to_string(),
				));
			}
		}
		Ok(())
	}
}
