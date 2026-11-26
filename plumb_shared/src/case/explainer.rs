//! The case renderer policy used for admission and playback.

use leptoskit_agent_ui::AgentUi;
use leptoskit_agent_ui::Limits;
use markdown::Constructs;
use markdown::ParseOptions;
use markdown::mdast::Node;

use super::CaseDocument;
use super::validate_sections::MAX_EXPLAINER_BYTES;
use crate::validation::InvalidField;
use crate::validation::Result;

/// A fresh renderer for a case explainer, with only local document state.
pub fn case_explainer_renderer() -> AgentUi {
	let renderer = AgentUi::new().show_errors(false).limits(Limits {
		max_source_bytes: MAX_EXPLAINER_BYTES,
		..Limits::default()
	});
	TYPED_INPUTS.into_iter().fold(renderer, AgentUi::without)
}

const TYPED_INPUTS: [&str; 2] = ["TextField", "NumberField"];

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
			check_input_components(&explainer.body).map_err(|message| {
				InvalidField::new(format!("explainers[{index}].body"), message)
			})?;
		}
		Ok(())
	}
}

fn check_input_components(body: &str) -> std::result::Result<(), String> {
	// The SDK keeps its parser private. Use its Markdown parser and dialect to inspect
	// reactive branches that the initial renderer leaves unevaluated.
	let options = ParseOptions {
		constructs: Constructs {
			code_indented: false,
			html_flow: false,
			html_text: false,
			mdx_jsx_flow: true,
			mdx_jsx_text: true,
			mdx_expression_flow: true,
			mdx_expression_text: true,
			..Constructs::gfm()
		},
		..ParseOptions::gfm()
	};
	let root = markdown::to_mdast(body, &options).map_err(|error| error.to_string())?;
	let mut pending = vec![&root];
	while let Some(node) = pending.pop() {
		let name = match node {
			Node::MdxJsxFlowElement(tag) => tag.name.as_deref(),
			Node::MdxJsxTextElement(tag) => tag.name.as_deref(),
			_ => None,
		};
		if let Some(name) = name.filter(|name| TYPED_INPUTS.contains(name)) {
			return Err(format!("<{name}> takes typed input from the reader"));
		}
		if let Some(children) = node.children() {
			pending.extend(children.iter().rev());
		}
	}
	Ok(())
}
