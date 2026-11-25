//! Dependency-free static validator for `leptoskit_agent_ui` explainer documents.
//!
//! Mirrors the parsing rules, built-in component registry, Tailwind class
//! restrictions, formula grammar, and safety limits of `leptoskit_agent_ui`
//! (at the pinned LeptosKit revision), plus Plumb's no-remote-resources and
//! ordinary-web-URL rules.

use std::collections::BTreeMap;
use std::collections::BTreeSet;

use crate::validation::InvalidField;
use crate::validation::Result;
use crate::validation::web_url;

/// Maximum size of a single explainer body, in bytes (within `leptoskit_agent_ui`'s 64 KiB cap).
pub(super) const MAX_EXPLAINER_BYTES: usize = 32 * 1024;
/// Maximum combined size of all explainers in a case, in bytes.
pub(super) const MAX_EXPLAINERS_TOTAL_BYTES: usize = 64 * 1024;

const MAX_NODES: usize = 1500;
const MAX_DEPTH: usize = 24;
const MAX_VARIABLES: usize = 128;
const MAX_VALUE_BYTES: usize = 4096;
const MAX_CHART_SERIES: usize = 8;
const MAX_CHART_POINTS: usize = 500;
const MAX_CLASS_LENGTH: usize = 512;
const MAX_CLASSES_PER_ELEMENT: usize = 32;
const MAX_FORMULA_BYTES: usize = 2048;
const MAX_FORMULA_DEPTH: u32 = 32;
const MAX_FORMULA_CHAIN: usize = 16;

/// Tailwind utilities refused by `leptoskit_agent_ui::class` after stripping
/// variant prefixes (`md:`, `dark:`) and `!`.
const REFUSED_CLASS_PREFIXES: &[&str] = &[
	"absolute",
	"fixed",
	"sticky",
	"inset",
	"top-",
	"right-",
	"bottom-",
	"left-",
	"start-",
	"end-",
	"z-",
	"translate",
	"-",
	"w-screen",
	"h-screen",
	"min-h-screen",
	"min-w-screen",
	"overflow-visible",
	"overflow-scroll",
	"overflow-auto",
	"overflow-x-",
	"overflow-y-",
];

/// Exact 27 built-in formula functions from `leptoskit_agent_ui::expr::FUNCTIONS`.
const FORMULA_FUNCTIONS: &[&str] = &[
	"sum", "avg", "min", "max", "len", "round", "floor", "ceil", "abs", "clamp", "pow", "if",
	"money", "percent", "format", "text", "number", "range", "repeat", "cumsum", "growth", "get",
	"pluck", "contains", "join", "reverse", "slice",
];

/// Disallowed URI schemes (case-insensitive) in links, attributes, or text.
const DISALLOWED_SCHEMES: &[&str] = &["javascript:", "vbscript:", "data:", "blob:", "file:"];

#[derive(Clone, Copy, PartialEq, Eq)]
enum ContentRule {
	None,
	Any,
	InertOnly,
}

#[derive(Clone, Copy)]
struct ComponentSpec {
	name: &'static str,
	inert: bool,
	content: ContentRule,
	allows_class: bool,
	props: &'static [&'static str],
	required: &'static [&'static str],
	variable_props: &'static [&'static str],
}

/// Exact 24 built-in components from `leptoskit_agent_ui::builtins::all`.
const COMPONENTS: &[ComponentSpec] = &[
	ComponentSpec {
		name: "View",
		inert: true,
		content: ContentRule::Any,
		allows_class: true,
		props: &[],
		required: &[],
		variable_props: &[],
	},
	ComponentSpec {
		name: "Text",
		inert: true,
		content: ContentRule::Any,
		allows_class: true,
		props: &[],
		required: &[],
		variable_props: &[],
	},
	ComponentSpec {
		name: "Stack",
		inert: true,
		content: ContentRule::Any,
		allows_class: true,
		props: &["gap"],
		required: &[],
		variable_props: &[],
	},
	ComponentSpec {
		name: "Row",
		inert: true,
		content: ContentRule::Any,
		allows_class: true,
		props: &["gap", "equal", "wrap", "align", "justify"],
		required: &[],
		variable_props: &[],
	},
	ComponentSpec {
		name: "Card",
		inert: true,
		content: ContentRule::Any,
		allows_class: true,
		props: &["title", "subtitle"],
		required: &[],
		variable_props: &[],
	},
	ComponentSpec {
		name: "Callout",
		inert: true,
		content: ContentRule::Any,
		allows_class: true,
		props: &["kind", "title"],
		required: &[],
		variable_props: &[],
	},
	ComponentSpec {
		name: "Divider",
		inert: true,
		content: ContentRule::None,
		allows_class: true,
		props: &[],
		required: &[],
		variable_props: &[],
	},
	ComponentSpec {
		name: "Show",
		inert: true,
		content: ContentRule::Any,
		allows_class: true,
		props: &["when"],
		required: &["when"],
		variable_props: &[],
	},
	ComponentSpec {
		name: "Var",
		inert: true,
		content: ContentRule::None,
		allows_class: false,
		props: &["name", "value"],
		required: &["name", "value"],
		variable_props: &[],
	},
	ComponentSpec {
		name: "Let",
		inert: true,
		content: ContentRule::None,
		allows_class: false,
		props: &["name", "value"],
		required: &["name", "value"],
		variable_props: &[],
	},
	ComponentSpec {
		name: "Stat",
		inert: true,
		content: ContentRule::None,
		allows_class: true,
		props: &["label", "value", "format", "delta", "good", "caption"],
		required: &["label", "value"],
		variable_props: &[],
	},
	ComponentSpec {
		name: "Progress",
		inert: true,
		content: ContentRule::None,
		allows_class: true,
		props: &["value", "max", "label", "format", "tone"],
		required: &["value"],
		variable_props: &[],
	},
	ComponentSpec {
		name: "Spinner",
		inert: true,
		content: ContentRule::None,
		allows_class: true,
		props: &["label"],
		required: &[],
		variable_props: &[],
	},
	ComponentSpec {
		name: "Chart",
		inert: true,
		content: ContentRule::Any,
		allows_class: true,
		props: &[
			"type", "labels", "values", "name", "title", "format", "height",
		],
		required: &[],
		variable_props: &[],
	},
	ComponentSpec {
		name: "Series",
		inert: true,
		content: ContentRule::None,
		allows_class: true,
		props: &["name", "values"],
		required: &["name", "values"],
		variable_props: &[],
	},
	ComponentSpec {
		name: "DataTable",
		inert: true,
		content: ContentRule::None,
		allows_class: true,
		props: &["rows", "columns", "headers", "money"],
		required: &["rows"],
		variable_props: &[],
	},
	ComponentSpec {
		name: "Button",
		inert: false,
		content: ContentRule::Any,
		allows_class: true,
		props: &["action", "value", "set", "to", "label", "variant"],
		required: &[],
		variable_props: &["set"],
	},
	ComponentSpec {
		name: "Pressable",
		inert: false,
		content: ContentRule::InertOnly,
		allows_class: true,
		props: &["action", "value", "set", "to", "label"],
		required: &["label"],
		variable_props: &["set"],
	},
	ComponentSpec {
		name: "Slider",
		inert: false,
		content: ContentRule::None,
		allows_class: true,
		props: &["bind", "min", "max", "step", "label", "format"],
		required: &["bind", "min", "max"],
		variable_props: &["bind"],
	},
	ComponentSpec {
		name: "Stepper",
		inert: false,
		content: ContentRule::None,
		allows_class: true,
		props: &["bind", "step", "min", "max", "label", "format"],
		required: &["bind"],
		variable_props: &["bind"],
	},
	ComponentSpec {
		name: "NumberField",
		inert: false,
		content: ContentRule::None,
		allows_class: true,
		props: &["bind", "label", "placeholder"],
		required: &["bind"],
		variable_props: &["bind"],
	},
	ComponentSpec {
		name: "TextField",
		inert: false,
		content: ContentRule::None,
		allows_class: true,
		props: &["bind", "label", "placeholder"],
		required: &["bind"],
		variable_props: &["bind"],
	},
	ComponentSpec {
		name: "Choice",
		inert: false,
		content: ContentRule::None,
		allows_class: true,
		props: &["bind", "options", "labels", "label", "kind"],
		required: &["bind", "options"],
		variable_props: &["bind"],
	},
	ComponentSpec {
		name: "Toggle",
		inert: false,
		content: ContentRule::None,
		allows_class: true,
		props: &["bind", "label", "kind"],
		required: &["bind", "label"],
		variable_props: &["bind"],
	},
];

fn lookup_component(name: &str) -> Option<ComponentSpec> {
	COMPONENTS.iter().copied().find(|spec| spec.name == name)
}

/// Validates an explainer document body against `leptoskit_agent_ui` and Plumb's safety rules.
pub(super) fn validate_body(field: &str, body: &str) -> Result {
	if body.trim().is_empty() || body.contains('\0') || body.len() > MAX_EXPLAINER_BYTES {
		return Err(InvalidField::new(
			field,
			format!(
				"expected nonblank explainer markup of at most {MAX_EXPLAINER_BYTES} bytes, without NULs"
			),
		));
	}

	let mut state = ValidatorState::new(field);
	state.scan(body)?;
	state.finish()
}

struct OpenTag {
	name: String,
	content: ContentRule,
	has_label_prop: bool,
	has_text_content: bool,
	chart_has_values: bool,
	chart_series_count: usize,
	chart_points: usize,
}

enum AttrVal {
	BoolTrue,
	Literal(String),
	Expr(String),
}

struct ValidatorState<'a> {
	field: &'a str,
	stack: Vec<OpenTag>,
	nodes: usize,
	input_vars: BTreeSet<String>,
	let_deps: BTreeMap<String, BTreeSet<String>>,
	all_vars: BTreeSet<String>,
	required_inputs: Vec<String>,
	referenced_vars: BTreeSet<String>,
}

impl<'a> ValidatorState<'a> {
	fn new(field: &'a str) -> Self {
		Self {
			field,
			stack: Vec::new(),
			nodes: 0,
			input_vars: BTreeSet::new(),
			let_deps: BTreeMap::new(),
			all_vars: BTreeSet::new(),
			required_inputs: Vec::new(),
			referenced_vars: BTreeSet::new(),
		}
	}

	fn err(&self, message: impl Into<String>) -> InvalidField {
		InvalidField::new(self.field, message)
	}

	fn scan(&mut self, source: &str) -> Result {
		let bytes = source.as_bytes();
		let mut i = 0;
		let mut at_line_start = true;
		let mut fence: Option<(u8, usize)> = None;

		while i < bytes.len() {
			if at_line_start {
				if let Some((next_i, new_fence)) = check_fence_line(source, i, fence) {
					fence = new_fence;
					i = next_i;
					at_line_start = true;
					continue;
				}
				if fence.is_some() {
					i = advance_line(bytes, i);
					at_line_start = true;
					continue;
				}
			}

			let Some(ch) = source[i..].chars().next() else {
				break;
			};
			match ch {
				'\n' => {
					i += 1;
					at_line_start = true;
				}
				'`' => {
					i = skip_inline_code(bytes, i);
					at_line_start = false;
					self.note_content()?;
				}
				'!' if bytes.get(i + 1) == Some(&b'[') => {
					return Err(
						self.err("images and remote resources are not allowed in explainers")
					);
				}
				'[' => {
					if let Some((label, dest, end)) = parse_markdown_link(source, i) {
						if label.contains("![") {
							return Err(self
								.err("images and remote resources are not allowed in explainers"));
						}
						if contains_raw_html_tag(label) {
							return Err(self.err(
								"raw HTML tags are not supported; use leptoskit_agent_ui components",
							));
						}
						web_url(self.field, dest)?;
						self.note_content()?;
						i = end;
					} else {
						self.note_content()?;
						i += 1;
					}
					at_line_start = false;
				}
				'<' => {
					if let Some(next_i) = self.handle_angle(source, i)? {
						i = next_i;
					} else {
						self.note_content()?;
						i += 1;
					}
					at_line_start = false;
				}
				'{' => {
					let (expr_src, end) = read_braced_expr(source, i, self.field)?;
					let parsed = parse_formula(expr_src, self.field)?;
					self.referenced_vars.extend(parsed.vars_read);
					self.note_content()?;
					i = end;
					at_line_start = false;
				}
				'}' => {
					return Err(self.err("unmatched `}` in explainer markup"));
				}
				_ => {
					if !ch.is_whitespace() {
						if has_disallowed_scheme_at(source, i) {
							return Err(self.err("disallowed URI scheme in explainer markup"));
						}
						self.note_content()?;
					}
					i += ch.len_utf8();
					at_line_start = false;
				}
			}
		}

		if fence.is_some() {
			return Err(self.err("unclosed fenced code block in explainer markup"));
		}

		Ok(())
	}

	fn note_content(&mut self) -> Result {
		if let Some(top) = self.stack.last_mut() {
			if top.content == ContentRule::None {
				return Err(InvalidField::new(
					self.field,
					format!("<{}> takes no content between its tags", top.name),
				));
			}
			top.has_text_content = true;
		}
		Ok(())
	}

	fn handle_angle(&mut self, source: &str, start: usize) -> Result<Option<usize>> {
		let rest = &source[start + 1..];
		let Some(first) = rest.chars().next() else {
			return Ok(None);
		};

		match first {
			'>' => {
				self.push_tag(OpenTag {
					name: String::new(),
					content: ContentRule::Any,
					has_label_prop: false,
					has_text_content: false,
					chart_has_values: false,
					chart_series_count: 0,
					chart_points: 0,
				})?;
				Ok(Some(start + 2))
			}
			'/' => self.handle_closing_tag(source, start).map(Some),
			'!' | '?' => {
				Err(self.err("raw HTML is not supported; use leptoskit_agent_ui components"))
			}
			c if c.is_ascii_lowercase() => {
				Err(self.err("raw HTML tags are not supported; use leptoskit_agent_ui components"))
			}
			c if c.is_ascii_uppercase() => self.handle_opening_tag(source, start).map(Some),
			_ => Ok(None),
		}
	}

	fn handle_closing_tag(&mut self, source: &str, start: usize) -> Result<usize> {
		let rest = &source[start + 2..];
		let Some(rel_end) = rest.find('>') else {
			return Err(self.err("unclosed closing tag in explainer markup"));
		};
		let name = rest[..rel_end].trim();
		let Some(top) = self.stack.pop() else {
			return Err(self.err(format!("unexpected closing tag `</{name}>`")));
		};
		if top.name != name {
			return Err(self.err(format!(
				"mismatched closing tag `</{name}>`; expected `</{}>`",
				top.name
			)));
		}

		if top.name == "Button" && !top.has_label_prop && !top.has_text_content {
			return Err(self.err("<Button> needs a `label` prop or text content"));
		}
		if top.name == "Chart" && !top.chart_has_values && top.chart_series_count == 0 {
			return Err(self.err("<Chart> needs `values` or at least one <Series> child"));
		}

		Ok(start + 2 + rel_end + 1)
	}

	fn handle_opening_tag(&mut self, source: &str, start: usize) -> Result<usize> {
		let bytes = source.as_bytes();
		let mut i = start + 1;
		while i < bytes.len()
			&& (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] == b'.')
		{
			i += 1;
		}
		let name = &source[start + 1..i];
		let spec = lookup_component(name)
			.ok_or_else(|| self.err(format!("unknown leptoskit_agent_ui component `<{name}>`")))?;

		let (attrs, self_closing, end) = parse_tag_attrs(source, i, name, self.field)?;
		self.validate_component(spec, &attrs, self_closing)?;
		Ok(end)
	}

	fn validate_component(
		&mut self,
		spec: ComponentSpec,
		attrs: &BTreeMap<String, AttrVal>,
		self_closing: bool,
	) -> Result {
		if matches!(spec.name, "Var" | "Let") {
			return self.validate_declaration(spec, attrs, self_closing);
		}

		if let Some(parent) = self.stack.last()
			&& parent.content == ContentRule::None
		{
			return Err(self.err(format!(
				"<{}> takes no content between its tags",
				parent.name
			)));
		}

		if self
			.stack
			.iter()
			.any(|open| open.content == ContentRule::InertOnly)
			&& !spec.inert
		{
			return Err(self.err(format!("<{}> cannot sit inside <Pressable>", spec.name)));
		}

		if spec.name == "Series" && self.stack.last().is_none_or(|top| top.name != "Chart") {
			return Err(self.err("<Series> belongs directly inside a <Chart>"));
		}

		self.nodes += 1;
		if self.nodes > MAX_NODES {
			return Err(self.err(format!("explainer exceeds {MAX_NODES} elements")));
		}

		self.validate_props(spec, attrs)?;
		let chart_points = self.validate_component_specific(spec, attrs)?;

		if spec.name == "Series"
			&& let Some(chart) = self.stack.last_mut()
		{
			chart.chart_series_count += 1;
			if chart.chart_series_count > MAX_CHART_SERIES {
				return Err(self.err(format!("<Chart> draws at most {MAX_CHART_SERIES} series")));
			}
			chart.chart_points = chart.chart_points.saturating_add(chart_points);
			if chart.chart_points > MAX_CHART_POINTS {
				return Err(self.err(format!("<Chart> draws at most {MAX_CHART_POINTS} points")));
			}
		}

		if self_closing {
			if spec.name == "Button" && !attrs.contains_key("label") {
				return Err(self.err("<Button> needs a `label` prop or text content"));
			}
			if spec.name == "Chart" && !attrs.contains_key("values") {
				return Err(self.err("<Chart> needs `values` or at least one <Series> child"));
			}
			return Ok(());
		}

		let chart_has_values = attrs.contains_key("values");
		self.push_tag(OpenTag {
			name: spec.name.to_owned(),
			content: spec.content,
			has_label_prop: attrs.contains_key("label"),
			has_text_content: false,
			chart_has_values,
			chart_series_count: usize::from(spec.name == "Chart" && chart_has_values),
			chart_points,
		})
	}

	fn validate_declaration(
		&mut self,
		spec: ComponentSpec,
		attrs: &BTreeMap<String, AttrVal>,
		self_closing: bool,
	) -> Result {
		if !self_closing {
			return Err(self.err(format!("<{}> must be self-closing", spec.name)));
		}
		for prop in attrs.keys() {
			if !spec.props.contains(&prop.as_str()) {
				return Err(self.err(format!(
					"<{}> takes only `name` and `value`, not `{prop}`",
					spec.name
				)));
			}
		}
		let Some(AttrVal::Literal(var_name)) = attrs.get("name") else {
			return Err(self.err(format!(
				"<{}> needs its `name` as a string literal",
				spec.name
			)));
		};
		if !is_identifier(var_name) {
			return Err(self.err(format!("`{var_name}` is not a valid variable identifier")));
		}

		let mut deps = BTreeSet::new();
		match attrs.get("value") {
			Some(AttrVal::Literal(text)) => {
				if text.len() > MAX_VALUE_BYTES {
					return Err(self.err(format!(
						"`{var_name}` exceeds the {MAX_VALUE_BYTES}-byte value limit"
					)));
				}
				if contains_disallowed_scheme(text) {
					return Err(self.err("disallowed URI scheme in variable value"));
				}
			}
			Some(AttrVal::Expr(expr)) => {
				let parsed = parse_formula(expr, self.field)?;
				deps.extend(parsed.vars_read.iter().cloned());
				self.referenced_vars.extend(parsed.vars_read);
			}
			Some(AttrVal::BoolTrue) => {}
			None => {
				return Err(self.err(format!("<{}> requires `value`", spec.name)));
			}
		}

		self.all_vars.insert(var_name.clone());
		if self.all_vars.len() > MAX_VARIABLES {
			return Err(self.err(format!("explainer is limited to {MAX_VARIABLES} variables")));
		}

		if spec.name == "Var" {
			self.let_deps.remove(var_name);
			self.input_vars.insert(var_name.clone());
		} else {
			self.input_vars.remove(var_name);
			self.let_deps.insert(var_name.clone(), deps);
		}
		Ok(())
	}

	fn validate_props(&mut self, spec: ComponentSpec, attrs: &BTreeMap<String, AttrVal>) -> Result {
		for required in spec.required {
			if !attrs.contains_key(*required) {
				return Err(self.err(format!("<{}> requires `{required}`", spec.name)));
			}
		}

		for (prop, value) in attrs {
			if prop == "class" {
				if !spec.allows_class {
					return Err(self.err(format!("<{}> does not accept `class`", spec.name)));
				}
				match value {
					AttrVal::Literal(classes) => check_classes(self.field, classes)?,
					AttrVal::Expr(expr) => {
						let parsed = parse_formula(expr, self.field)?;
						for literal in &parsed.string_literals {
							check_classes(self.field, literal)?;
						}
						self.referenced_vars.extend(parsed.vars_read);
					}
					AttrVal::BoolTrue => {
						return Err(self.err(format!("<{}> `class` needs class names", spec.name)));
					}
				}
				continue;
			}

			if !spec.props.contains(&prop.as_str()) {
				return Err(self.err(format!("<{}> has no prop `{prop}`", spec.name)));
			}

			if spec.variable_props.contains(&prop.as_str()) {
				let var_name = match value {
					AttrVal::Literal(name) => name.clone(),
					AttrVal::Expr(expr) => {
						let parsed = parse_formula(expr, self.field)?;
						parsed.bare_var.ok_or_else(|| {
							self.err(format!("<{}> `{prop}` must name a variable", spec.name))
						})?
					}
					AttrVal::BoolTrue => {
						return Err(
							self.err(format!("<{}> `{prop}` must name a variable", spec.name))
						);
					}
				};
				self.required_inputs.push(var_name);
				continue;
			}

			match value {
				AttrVal::Literal(text) => {
					if contains_disallowed_scheme(text) {
						return Err(self.err(format!(
							"<{}> `{prop}` contains a disallowed URI scheme",
							spec.name
						)));
					}
				}
				AttrVal::Expr(expr) => {
					let parsed = parse_formula(expr, self.field)?;
					self.referenced_vars.extend(parsed.vars_read);
				}
				AttrVal::BoolTrue => {}
			}
		}

		Ok(())
	}

	fn validate_component_specific(
		&self,
		spec: ComponentSpec,
		attrs: &BTreeMap<String, AttrVal>,
	) -> Result<usize> {
		match spec.name {
			"Chart" => {
				if let Some(AttrVal::Literal(kind)) = attrs.get("type")
					&& !matches!(kind.as_str(), "bar" | "line" | "area" | "pie" | "donut")
				{
					return Err(self.err(format!(
						"<Chart> `type` must be bar, line, area, pie, or donut, not `{kind}`"
					)));
				}
				let values_len = const_list_len(attrs.get("values"), self.field)?;
				if values_len == Some(0) {
					return Err(self.err("<Chart> `values` must not be empty"));
				}
				if let (Some(labels_len), Some(v_len)) =
					(const_list_len(attrs.get("labels"), self.field)?, values_len)
					&& labels_len > 0
					&& labels_len != v_len
				{
					return Err(self.err(format!(
						"<Chart> has {labels_len} labels for {v_len} values"
					)));
				}
				let points = values_len.unwrap_or(0);
				if points > MAX_CHART_POINTS {
					return Err(
						self.err(format!("<Chart> draws at most {MAX_CHART_POINTS} points"))
					);
				}
				Ok(points)
			}
			"Series" => {
				let values_len = const_list_len(attrs.get("values"), self.field)?;
				if values_len == Some(0) {
					return Err(self.err("<Series> `values` must not be empty"));
				}
				Ok(values_len.unwrap_or(0))
			}
			"Slider" => {
				let min = const_number(attrs.get("min"), self.field)?;
				let max = const_number(attrs.get("max"), self.field)?;
				if let (Some(lo), Some(hi)) = (min, max) {
					if lo >= hi {
						return Err(self.err("<Slider> `max` must be greater than `min`"));
					}
					if let Some(step) = const_number(attrs.get("step"), self.field)?
						&& (step.abs() <= 0.0 || step.abs() > hi - lo)
					{
						return Err(
							self.err("<Slider> `step` must be positive and at most `max - min`")
						);
					}
				}
				Ok(0)
			}
			"Progress" => {
				if let Some(max) = const_number(attrs.get("max"), self.field)?
					&& max <= 0.0
				{
					return Err(self.err("<Progress> `max` must be greater than 0"));
				}
				Ok(0)
			}
			"Pressable" => {
				if let Some(AttrVal::Literal(label)) = attrs.get("label")
					&& label.trim().is_empty()
				{
					return Err(self.err("<Pressable> `label` must be nonblank"));
				}
				Ok(0)
			}
			_ => Ok(0),
		}
	}

	fn push_tag(&mut self, tag: OpenTag) -> Result {
		if self.stack.len() >= MAX_DEPTH {
			return Err(self.err(format!("components nest more than {MAX_DEPTH} deep")));
		}
		self.stack.push(tag);
		Ok(())
	}

	fn finish(self) -> Result {
		if let Some(unclosed) = self.stack.last() {
			return Err(self.err(format!("unclosed component `<{}>`", unclosed.name)));
		}

		for name in &self.required_inputs {
			if !self.input_vars.contains(name) {
				return Err(self.err(format!(
					"input binding `{name}` must target a variable declared with <Var name=\"{name}\" ... />"
				)));
			}
		}

		for name in &self.referenced_vars {
			if !self.all_vars.contains(name) {
				return Err(self.err(format!("formula references undeclared variable `{name}`")));
			}
		}

		for start in self.let_deps.keys() {
			let mut visiting = BTreeSet::new();
			check_let_chain(start, &self.let_deps, &mut visiting, 0, self.field)?;
		}

		Ok(())
	}
}

fn check_let_chain(
	name: &str,
	deps: &BTreeMap<String, BTreeSet<String>>,
	visiting: &mut BTreeSet<String>,
	depth: usize,
	field: &str,
) -> Result {
	if depth > MAX_FORMULA_CHAIN {
		return Err(InvalidField::new(
			field,
			format!("formula chain for `{name}` exceeds {MAX_FORMULA_CHAIN} levels"),
		));
	}
	if !visiting.insert(name.to_owned()) {
		return Err(InvalidField::new(
			field,
			format!("formula `{name}` refers to itself cyclically"),
		));
	}
	if let Some(children) = deps.get(name) {
		for child in children {
			if deps.contains_key(child) {
				check_let_chain(child, deps, visiting, depth + 1, field)?;
			}
		}
	}
	visiting.remove(name);
	Ok(())
}

/// Validates a `class` attribute against the exact rules of `leptoskit_agent_ui::class`.
fn check_classes(field: &str, classes: &str) -> Result {
	if classes.len() > MAX_CLASS_LENGTH {
		return Err(InvalidField::new(
			field,
			format!("class attribute exceeds {MAX_CLASS_LENGTH} bytes"),
		));
	}

	let mut count = 0;
	for class in classes.split_whitespace() {
		count += 1;
		if count > MAX_CLASSES_PER_ELEMENT {
			return Err(InvalidField::new(
				field,
				format!("element exceeds {MAX_CLASSES_PER_ELEMENT} classes"),
			));
		}

		let utility = class.rsplit(':').next().unwrap_or(class);
		let utility = utility.strip_prefix('!').unwrap_or(utility);

		if REFUSED_CLASS_PREFIXES
			.iter()
			.any(|prefix| utility.starts_with(*prefix))
		{
			return Err(InvalidField::new(
				field,
				format!("class `{class}` is refused by leptoskit_agent_ui"),
			));
		}
	}

	Ok(())
}

fn check_fence_line(
	source: &str,
	line_start: usize,
	active: Option<(u8, usize)>,
) -> Option<(usize, Option<(u8, usize)>)> {
	let bytes = source.as_bytes();
	let mut i = line_start;
	let mut spaces = 0;
	while i < bytes.len() && bytes[i] == b' ' && spaces < 3 {
		i += 1;
		spaces += 1;
	}
	let marker = *bytes.get(i)?;
	if marker != b'`' && marker != b'~' {
		return None;
	}
	let mut len = 0;
	while bytes.get(i + len) == Some(&marker) {
		len += 1;
	}
	if len < 3 {
		return None;
	}
	let next_line = advance_line(bytes, i + len);
	match active {
		None => {
			if marker == b'`' && source[i + len..next_line].contains('`') {
				return None;
			}
			Some((next_line, Some((marker, len))))
		}
		Some((open_marker, open_len)) => {
			if open_marker == marker
				&& len >= open_len
				&& source[i + len..next_line].trim().is_empty()
			{
				Some((next_line, None))
			} else {
				None
			}
		}
	}
}

fn advance_line(bytes: &[u8], mut i: usize) -> usize {
	while i < bytes.len() {
		let b = bytes[i];
		i += 1;
		if b == b'\n' {
			break;
		}
	}
	i
}

fn skip_inline_code(bytes: &[u8], start: usize) -> usize {
	let mut ticks = 0;
	while bytes.get(start + ticks) == Some(&b'`') {
		ticks += 1;
	}
	let mut i = start + ticks;
	while i < bytes.len() {
		if bytes[i] == b'`' {
			let mut run = 0;
			while bytes.get(i + run) == Some(&b'`') {
				run += 1;
			}
			if run == ticks {
				return i + run;
			}
			i += run;
		} else {
			i += 1;
		}
	}
	start + ticks
}

fn contains_raw_html_tag(text: &str) -> bool {
	let bytes = text.as_bytes();
	for (i, &b) in bytes.iter().enumerate() {
		if b == b'<'
			&& let Some(&next) = bytes.get(i + 1)
			&& (next.is_ascii_lowercase() || matches!(next, b'/' | b'!' | b'?'))
		{
			return true;
		}
	}
	false
}

fn parse_markdown_link(source: &str, start: usize) -> Option<(&str, &str, usize)> {
	let bytes = source.as_bytes();
	let mut i = start + 1;
	let mut bracket_depth = 1_usize;
	while i < bytes.len() && bracket_depth > 0 {
		match bytes[i] {
			b'\\' if i + 1 < bytes.len() => i += 2,
			b'[' => {
				bracket_depth += 1;
				i += 1;
			}
			b']' => {
				bracket_depth -= 1;
				i += 1;
			}
			b'\n' if bytes.get(i + 1) == Some(&b'\n') => return None,
			_ => i += 1,
		}
	}
	if bracket_depth != 0 || bytes.get(i) != Some(&b'(') {
		return None;
	}
	let label = &source[start + 1..i - 1];
	let dest_start = i + 1;
	let mut j = dest_start;
	let mut paren_depth = 1_usize;
	while j < bytes.len() && paren_depth > 0 {
		match bytes[j] {
			b'\\' if j + 1 < bytes.len() => j += 2,
			b'(' => {
				paren_depth += 1;
				j += 1;
			}
			b')' => {
				paren_depth -= 1;
				j += 1;
			}
			b'\n' => return None,
			_ => j += 1,
		}
	}
	if paren_depth != 0 {
		return None;
	}
	let raw = source[dest_start..j - 1].trim();
	let dest = raw
		.split_whitespace()
		.next()
		.unwrap_or("")
		.trim_start_matches('<')
		.trim_end_matches('>');
	Some((label, dest, j))
}

fn parse_tag_attrs(
	source: &str,
	mut i: usize,
	tag_name: &str,
	field: &str,
) -> Result<(BTreeMap<String, AttrVal>, bool, usize)> {
	let bytes = source.as_bytes();
	let mut attrs = BTreeMap::new();

	loop {
		while i < bytes.len() && bytes[i].is_ascii_whitespace() {
			i += 1;
		}
		if i >= bytes.len() {
			return Err(InvalidField::new(
				field,
				format!("unclosed tag `<{tag_name}>`"),
			));
		}
		if bytes[i] == b'>' {
			return Ok((attrs, false, i + 1));
		}
		if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'>') {
			return Ok((attrs, true, i + 2));
		}
		if bytes[i] == b'{' {
			return Err(InvalidField::new(
				field,
				format!("<{tag_name}> does not take `{{...}}` spreads"),
			));
		}

		let name_start = i;
		while i < bytes.len()
			&& (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] == b'-')
		{
			i += 1;
		}
		if i == name_start {
			return Err(InvalidField::new(
				field,
				format!("unexpected character in `<{tag_name}>` attributes"),
			));
		}
		let attr_name = source[name_start..i].to_owned();

		while i < bytes.len() && bytes[i].is_ascii_whitespace() {
			i += 1;
		}

		let val = if bytes.get(i) == Some(&b'=') {
			let (parsed_val, next_i) =
				parse_attr_value(source, i + 1, &attr_name, tag_name, field)?;
			i = next_i;
			parsed_val
		} else {
			AttrVal::BoolTrue
		};

		if attrs.insert(attr_name.clone(), val).is_some() {
			return Err(InvalidField::new(
				field,
				format!("duplicate attribute `{attr_name}` on `<{tag_name}>`"),
			));
		}
	}
}

fn parse_attr_value(
	source: &str,
	mut i: usize,
	attr_name: &str,
	tag_name: &str,
	field: &str,
) -> Result<(AttrVal, usize)> {
	let bytes = source.as_bytes();
	while i < bytes.len() && bytes[i].is_ascii_whitespace() {
		i += 1;
	}
	match bytes.get(i) {
		Some(quote @ (b'"' | b'\'')) => {
			let q = *quote;
			i += 1;
			let lit_start = i;
			while i < bytes.len() && bytes[i] != q {
				i += 1;
			}
			if i >= bytes.len() {
				return Err(InvalidField::new(
					field,
					format!("unterminated attribute string in `<{tag_name}>`"),
				));
			}
			let lit = source[lit_start..i].to_owned();
			Ok((AttrVal::Literal(lit), i + 1))
		}
		Some(b'{') => {
			let (expr, end) = read_braced_expr(source, i, field)?;
			Ok((AttrVal::Expr(expr.to_owned()), end))
		}
		_ => {
			Err(InvalidField::new(
				field,
				format!("expected quoted string or `{{expr}}` for `{attr_name}` in `<{tag_name}>`"),
			))
		}
	}
}

fn read_braced_expr<'a>(source: &'a str, start: usize, field: &str) -> Result<(&'a str, usize)> {
	let bytes = source.as_bytes();
	let mut i = start + 1;
	let mut depth = 1_usize;
	while i < bytes.len() && depth > 0 {
		match bytes[i] {
			b'"' | b'\'' => {
				let quote = bytes[i];
				i += 1;
				while i < bytes.len() && bytes[i] != quote {
					if bytes[i] == b'\\' && i + 1 < bytes.len() {
						i += 2;
					} else {
						i += 1;
					}
				}
				if i >= bytes.len() {
					return Err(InvalidField::new(
						field,
						"unterminated string inside `{...}` formula",
					));
				}
				i += 1;
			}
			b'{' => {
				depth += 1;
				i += 1;
			}
			b'}' => {
				depth -= 1;
				i += 1;
			}
			_ => i += 1,
		}
	}
	if depth != 0 {
		return Err(InvalidField::new(field, "unclosed `{...}` formula"));
	}
	Ok((&source[start + 1..i - 1], i))
}

fn is_identifier(name: &str) -> bool {
	let mut chars = name.chars();
	chars
		.next()
		.is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
		&& chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
		&& !matches!(name, "true" | "false" | "null")
}

fn has_disallowed_scheme_at(text: &str, index: usize) -> bool {
	let prev_alnum = text[..index]
		.chars()
		.next_back()
		.is_some_and(char::is_alphanumeric);
	if prev_alnum {
		return false;
	}
	let tail = &text[index..];
	DISALLOWED_SCHEMES.iter().any(|scheme| {
		tail.len() >= scheme.len()
			&& tail.is_char_boundary(scheme.len())
			&& tail[..scheme.len()].eq_ignore_ascii_case(scheme)
	})
}

fn contains_disallowed_scheme(text: &str) -> bool {
	text.char_indices()
		.any(|(idx, _)| has_disallowed_scheme_at(text, idx))
}

fn const_number(attr: Option<&AttrVal>, field: &str) -> Result<Option<f64>> {
	match attr {
		Some(AttrVal::Literal(text)) => Ok(text.trim().parse::<f64>().ok()),
		Some(AttrVal::Expr(expr)) => Ok(parse_formula(expr, field)?.const_number),
		_ => Ok(None),
	}
}

fn const_list_len(attr: Option<&AttrVal>, field: &str) -> Result<Option<usize>> {
	match attr {
		Some(AttrVal::Expr(expr)) => Ok(parse_formula(expr, field)?.const_list_len),
		_ => Ok(None),
	}
}

// ---------------------------------------------------------------------------
// Formula parser mirroring `leptoskit_agent_ui::expr`
// ---------------------------------------------------------------------------

struct ParsedFormula {
	vars_read: BTreeSet<String>,
	string_literals: Vec<String>,
	const_number: Option<f64>,
	const_list_len: Option<usize>,
	bare_var: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
	Num(f64),
	Str(String),
	Name(String),
	Sym(&'static str),
}

const SYMBOLS: [&str; 22] = [
	"==", "!=", "<=", ">=", "&&", "||", "+", "-", "*", "/", "%", "<", ">", "!", "?", ":", "(", ")",
	"[", "]", ",", ".",
];

fn tokenize_formula(source: &str, field: &str) -> Result<Vec<Tok>> {
	if source.len() > MAX_FORMULA_BYTES {
		return Err(InvalidField::new(
			field,
			format!("formula exceeds {MAX_FORMULA_BYTES} bytes"),
		));
	}
	if source.trim().is_empty() {
		return Err(InvalidField::new(field, "empty `{}` formula"));
	}

	let mut tokens = Vec::new();
	let mut rest = source;

	while let Some(ch) = rest.chars().next() {
		if ch.is_whitespace() {
			rest = &rest[ch.len_utf8()..];
		} else if ch.is_ascii_digit()
			|| (ch == '.' && rest[1..].starts_with(|next: char| next.is_ascii_digit()))
		{
			let end = rest
				.find(|next: char| !(next.is_ascii_digit() || next == '.' || next == '_'))
				.unwrap_or(rest.len());
			let digits = rest[..end].replace('_', "");
			let num: f64 = digits.parse().map_err(|_| {
				InvalidField::new(
					field,
					format!("`{}` is not a valid number in formula", &rest[..end]),
				)
			})?;
			tokens.push(Tok::Num(num));
			rest = &rest[end..];
		} else if ch == '"' || ch == '\'' {
			let (text, rem) = read_formula_string(rest, ch, field)?;
			tokens.push(Tok::Str(text));
			rest = rem;
		} else if ch.is_alphabetic() || ch == '_' {
			let end = rest
				.find(|next: char| !(next.is_alphanumeric() || next == '_'))
				.unwrap_or(rest.len());
			tokens.push(Tok::Name(rest[..end].to_owned()));
			rest = &rest[end..];
		} else if let Some(sym) = SYMBOLS.iter().find(|sym| rest.starts_with(**sym)) {
			tokens.push(Tok::Sym(*sym));
			rest = &rest[sym.len()..];
		} else {
			return Err(InvalidField::new(
				field,
				format!("unexpected character `{ch}` in formula"),
			));
		}
	}

	Ok(tokens)
}

fn read_formula_string<'a>(source: &'a str, quote: char, field: &str) -> Result<(String, &'a str)> {
	let mut out = String::new();
	let mut chars = source.char_indices().skip(1);
	while let Some((idx, ch)) = chars.next() {
		if ch == quote {
			return Ok((out, &source[idx + ch.len_utf8()..]));
		}
		if ch == '\\' {
			match chars.next() {
				Some((_, 'n')) => out.push('\n'),
				Some((_, escaped)) => out.push(escaped),
				None => break,
			}
		} else {
			out.push(ch);
		}
	}
	Err(InvalidField::new(
		field,
		"unterminated string literal in formula",
	))
}

struct FormulaParser<'a> {
	field: &'a str,
	tokens: Vec<Tok>,
	pos: usize,
	depth: u32,
	vars_read: BTreeSet<String>,
	string_literals: Vec<String>,
}

enum ExprShape {
	Number(f64),
	List(usize),
	Variable(String),
	Other,
}

impl FormulaParser<'_> {
	fn peek(&self) -> Option<&Tok> {
		self.tokens.get(self.pos)
	}

	fn next_tok(&mut self) -> Option<Tok> {
		let tok = self.tokens.get(self.pos).cloned();
		if tok.is_some() {
			self.pos += 1;
		}
		tok
	}

	fn eat(&mut self, sym: &str) -> bool {
		if matches!(self.peek(), Some(Tok::Sym(found)) if *found == sym) {
			self.pos += 1;
			true
		} else {
			false
		}
	}

	fn expect(&mut self, sym: &str) -> Result {
		if self.eat(sym) {
			Ok(())
		} else {
			Err(InvalidField::new(
				self.field,
				format!("expected `{sym}` in formula"),
			))
		}
	}

	fn expr(&mut self) -> Result<ExprShape> {
		self.depth += 1;
		if self.depth > MAX_FORMULA_DEPTH {
			return Err(InvalidField::new(
				self.field,
				format!("formula nests more than {MAX_FORMULA_DEPTH} deep"),
			));
		}
		let shape = self.conditional()?;
		self.depth -= 1;
		Ok(shape)
	}

	fn conditional(&mut self) -> Result<ExprShape> {
		let shape = self.logical_or()?;
		if self.eat("?") {
			self.expr()?;
			self.expect(":")?;
			self.expr()?;
			return Ok(ExprShape::Other);
		}
		Ok(shape)
	}

	fn logical_or(&mut self) -> Result<ExprShape> {
		let mut shape = self.logical_and()?;
		while self.eat("||") {
			self.logical_and()?;
			shape = ExprShape::Other;
		}
		Ok(shape)
	}

	fn logical_and(&mut self) -> Result<ExprShape> {
		let mut shape = self.equality()?;
		while self.eat("&&") {
			self.equality()?;
			shape = ExprShape::Other;
		}
		Ok(shape)
	}

	fn equality(&mut self) -> Result<ExprShape> {
		let mut shape = self.comparison()?;
		while self.eat("==") || self.eat("!=") {
			self.comparison()?;
			shape = ExprShape::Other;
		}
		Ok(shape)
	}

	fn comparison(&mut self) -> Result<ExprShape> {
		let mut shape = self.additive()?;
		while self.eat("<") || self.eat("<=") || self.eat(">") || self.eat(">=") {
			self.additive()?;
			shape = ExprShape::Other;
		}
		Ok(shape)
	}

	fn additive(&mut self) -> Result<ExprShape> {
		let mut shape = self.multiplicative()?;
		while self.eat("+") || self.eat("-") {
			self.multiplicative()?;
			shape = ExprShape::Other;
		}
		Ok(shape)
	}

	fn multiplicative(&mut self) -> Result<ExprShape> {
		let mut shape = self.unary()?;
		while self.eat("*") || self.eat("/") || self.eat("%") {
			self.unary()?;
			shape = ExprShape::Other;
		}
		Ok(shape)
	}

	fn unary(&mut self) -> Result<ExprShape> {
		if self.eat("-") {
			return match self.unary()? {
				ExprShape::Number(n) => Ok(ExprShape::Number(-n)),
				_ => Ok(ExprShape::Other),
			};
		}
		if self.eat("!") {
			self.unary()?;
			return Ok(ExprShape::Other);
		}
		self.postfix()
	}

	fn postfix(&mut self) -> Result<ExprShape> {
		let mut shape = self.primary()?;
		loop {
			if self.eat(".") {
				match self.next_tok() {
					Some(Tok::Name(_)) => shape = ExprShape::Other,
					_ => {
						return Err(InvalidField::new(
							self.field,
							"expected field name after `.` in formula",
						));
					}
				}
			} else if self.eat("[") {
				self.expr()?;
				self.expect("]")?;
				shape = ExprShape::Other;
			} else {
				break;
			}
		}
		Ok(shape)
	}

	fn primary(&mut self) -> Result<ExprShape> {
		match self.next_tok() {
			Some(Tok::Num(n)) => Ok(ExprShape::Number(n)),
			Some(Tok::Str(s)) => {
				if contains_disallowed_scheme(&s) {
					return Err(InvalidField::new(
						self.field,
						"disallowed URI scheme in formula string",
					));
				}
				self.string_literals.push(s);
				Ok(ExprShape::Other)
			}
			Some(Tok::Name(name)) => {
				if self.eat("(") {
					if !FORMULA_FUNCTIONS.contains(&name.as_str()) {
						return Err(InvalidField::new(
							self.field,
							format!("unknown formula function `{name}`"),
						));
					}
					if !self.eat(")") {
						loop {
							self.expr()?;
							if !self.eat(",") {
								break;
							}
						}
						self.expect(")")?;
					}
					Ok(ExprShape::Other)
				} else if matches!(name.as_str(), "true" | "false" | "null") {
					Ok(ExprShape::Other)
				} else {
					self.vars_read.insert(name.clone());
					Ok(ExprShape::Variable(name))
				}
			}
			Some(Tok::Sym("(")) => {
				let inner = self.expr()?;
				self.expect(")")?;
				Ok(inner)
			}
			Some(Tok::Sym("[")) => {
				let mut count = 0_usize;
				if !self.eat("]") {
					loop {
						self.expr()?;
						count += 1;
						if !self.eat(",") {
							break;
						}
						if matches!(self.peek(), Some(Tok::Sym("]"))) {
							break;
						}
					}
					self.expect("]")?;
				}
				Ok(ExprShape::List(count))
			}
			_ => Err(InvalidField::new(self.field, "unexpected token in formula")),
		}
	}
}

fn parse_formula(source: &str, field: &str) -> Result<ParsedFormula> {
	let tokens = tokenize_formula(source, field)?;
	let mut parser = FormulaParser {
		field,
		tokens,
		pos: 0,
		depth: 0,
		vars_read: BTreeSet::new(),
		string_literals: Vec::new(),
	};
	let shape = parser.expr()?;
	if parser.peek().is_some() {
		return Err(InvalidField::new(
			field,
			"unexpected trailing tokens in formula",
		));
	}

	let (const_number, const_list_len, bare_var) = match shape {
		ExprShape::Number(n) => (Some(n), None, None),
		ExprShape::List(len) => (None, Some(len), None),
		ExprShape::Variable(v) => (None, None, Some(v)),
		ExprShape::Other => (None, None, None),
	};

	Ok(ParsedFormula {
		vars_read: parser.vars_read,
		string_literals: parser.string_literals,
		const_number,
		const_list_len,
		bare_var,
	})
}
