//! Shared operations backing both the `plumb` CLI and the MCP server.
//!
//! Every CLI command with `--json` serializes the exact same output type
//! returned in `structuredContent` by its corresponding MCP tool.

use std::collections::BTreeMap;
use std::str::FromStr;

use chrono::Utc;
use plumb_engine::Assumption;
use plumb_engine::BreakGoal;
use plumb_engine::BreakPoint;
use plumb_engine::BreakPointRequest;
use plumb_engine::Finding;
use plumb_engine::InputRole;
use plumb_engine::Inputs;
use plumb_engine::InstrumentId;
use plumb_engine::InstrumentSpec;
use plumb_engine::Robustness;
use plumb_engine::RobustnessRequest;
use plumb_engine::Span;
use plumb_engine::Verdict;
use plumb_engine::analysis::UpstreamRequest;
use plumb_engine::break_point;
use plumb_engine::catalogue;
use plumb_engine::describe;
use plumb_engine::instrument::evaluate_with;
use plumb_engine::robustness;
use plumb_engine::vehicles;
use plumb_shared::case::BUNDLED_CASES;
pub(crate) use plumb_shared::case::CASE_JSON_LIMIT as MAX_CASE_BYTES;
use plumb_shared::case::CASE_VERSION;
use plumb_shared::case::CaseDocument;
use plumb_shared::case::CaseSource;
use plumb_shared::case::Claim;
use plumb_shared::case::ClaimCheck;
use plumb_shared::case::EventTime;
use plumb_shared::case::Evidence;
use plumb_shared::case::EvidenceCheck;
use plumb_shared::case::Fit;
use plumb_shared::case::Hypothesis;
use plumb_shared::case::InputAssumption;
use plumb_shared::case::MIN_CASE_VERSION;
use plumb_shared::case::PhysicsCheck;
use plumb_shared::case::Place;
use plumb_shared::case::Point;
use plumb_shared::case::Prompt;
use plumb_shared::case::SourceKind;
use plumb_shared::case::Unknown;
use plumb_shared::records::CaseDetail;
use plumb_shared::records::CaseSummary;
use plumb_shared::records::Page;
use plumb_shared::records::PageRequest;
use plumb_shared::records::VerdictCounts;
use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;

use crate::error::CliError;
use crate::error::Result;
use crate::server::ServerClient;

const EXAMPLE_SOURCE_ID: &str = "engine-example";
const NO_VARIATION: &str = "No inputs varied. This run says nothing about robustness.";

/// Empty parameter object for tools that take no inputs.
#[derive(Debug, Default, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EmptyInput {}

/// Summary of one physics instrument in the catalogue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct InstrumentSummary {
	/// Instrument identifier, such as a dotted category and name.
	pub id: InstrumentId,
	/// Short display title.
	pub title: String,
	/// Plain-language question answered by the instrument.
	pub question: String,
	/// Claim tested by the instrument's verdict.
	pub claim: String,
	/// Number of SI inputs accepted by the instrument.
	pub input_count: usize,
	/// Stated modelling limits carried alongside every finding.
	pub limits: Vec<String>,
}

/// Output of `list_instruments`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct InstrumentListOutput {
	/// Every instrument compiled into the current engine, in catalogue order.
	pub instruments: Vec<InstrumentSummary>,
}

/// Input for `describe_instrument`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DescribeInstrumentInput {
	/// Instrument identifier from `list_instruments`.
	pub instrument: InstrumentId,
	/// Optional vehicle preset identifier to substitute documented ranges and sources.
	#[serde(default)]
	pub vehicle: Option<String>,
}

/// Output of `describe_instrument`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DescribeInstrumentOutput {
	/// Complete specification: question, claim, SI inputs with ranges, formulas, and limits.
	#[serde(flatten)]
	pub spec: InstrumentSpec,
	/// Vehicle preset applied to the specification, when one was requested.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub vehicle_preset: Option<String>,
}

/// Input for `evaluate_instrument`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EvaluateInput {
	/// Instrument identifier from `list_instruments`.
	pub instrument: InstrumentId,
	/// SI input values keyed by input name. Supply every input unless requesting an example.
	#[serde(default)]
	pub inputs: Inputs,
	/// Explicitly allow the instrument's example values for omitted inputs.
	#[serde(default)]
	pub example: bool,
}

/// Instrument evaluation with an explicit example marker.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EvaluateOutput {
	/// Whether the caller asked for an instrument example.
	pub example: bool,
	/// Physics result and the values it used.
	#[serde(flatten)]
	pub finding: Finding,
}

/// A caller-supplied low, most likely, and high value in SI units.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RangeInput {
	/// Low value.
	pub low: f64,
	/// Most likely value.
	pub likely: f64,
	/// High value.
	pub high: f64,
}

impl From<RangeInput> for Span {
	fn from(range: RangeInput) -> Self {
		Self::new(range.low, range.likely, range.high)
	}
}

/// Input for `find_break_point`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BreakPointInput {
	/// Instrument identifier from `list_instruments`.
	pub instrument: InstrumentId,
	/// Baseline SI values for every input unless requesting an example.
	#[serde(default)]
	pub inputs: Inputs,
	/// Explicitly allow the instrument's example values and range.
	#[serde(default)]
	pub example: bool,
	/// Input key to vary while searching for a verdict crossing.
	pub key: String,
	/// Target verdict change to search for. Defaults to `breaks`.
	#[serde(default = "default_break_goal")]
	pub goal: BreakGoal,
	/// Optional reported SI value to measure change against.
	#[serde(default)]
	pub reported: Option<f64>,
	/// Plausible range in SI units. Required unless requesting an example.
	#[serde(default)]
	pub plausible: Option<RangeInput>,
}

const fn default_break_goal() -> BreakGoal {
	BreakGoal::Breaks
}

/// Output of `find_break_point`, carrying the crossing alongside baseline assumptions and limits.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BreakPointOutput {
	/// Break-point search result and plain summary.
	#[serde(flatten)]
	pub break_point: BreakPoint,
	/// Whether the caller asked for an instrument example.
	pub example: bool,
	/// Inputs, assumptions, and limits at the starting point.
	#[serde(flatten)]
	pub baseline: Baseline,
}

/// Model context at the starting inputs, before any values are varied.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Baseline {
	/// Every SI value at the starting point.
	pub inputs: Inputs,
	/// Keys that used example values because they were omitted.
	pub defaulted: Vec<String>,
	/// Model assumptions at the starting point.
	pub assumptions: Vec<Assumption>,
	/// Stated limits of the instrument's physical model.
	pub limits: Vec<String>,
	/// An inconsistent starting combination can still be sampled for robustness.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub baseline_error: Option<String>,
}

/// Input for `estimate_robustness`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RobustnessInput {
	/// Instrument identifier from `list_instruments`.
	pub instrument: InstrumentId,
	/// Fixed SI input values. Supply each input here or in ranges unless requesting an example.
	#[serde(default)]
	pub inputs: Inputs,
	/// Explicitly allow the instrument's example inputs and ranges.
	#[serde(default)]
	pub example: bool,
	/// Specific input keys to sample. Supply a range for each unless requesting an example.
	#[serde(default)]
	pub vary: Option<Vec<String>>,
	/// Replacement plausible ranges keyed by input name.
	#[serde(default)]
	pub ranges: BTreeMap<String, RangeInput>,
	/// Number of samples to draw, from 1 to 2000. Defaults to 100.
	#[serde(default = "default_samples")]
	#[schemars(range(min = 1, max = 2000))]
	pub samples: u32,
	/// Deterministic PRNG seed. Defaults to 0.
	#[serde(default)]
	pub seed: u64,
	/// Optional upstream flight instrument to sample first and carry forward.
	#[serde(default)]
	pub upstream: Option<UpstreamInput>,
}

pub(crate) const DEFAULT_SAMPLES: u32 = 100;
const MAX_SAMPLES: u32 = 2000;

const fn default_samples() -> u32 {
	DEFAULT_SAMPLES
}

/// Caller-supplied baseline and ranges for the upstream flight instrument.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpstreamInput {
	/// The upstream instrument to sample.
	pub instrument: InstrumentId,
	/// Upstream SI inputs held fixed across samples.
	#[serde(default)]
	pub inputs: Inputs,
	/// Upstream keys to sample.
	#[serde(default)]
	pub vary: Option<Vec<String>>,
	/// Upstream SI ranges to sample.
	#[serde(default)]
	pub ranges: BTreeMap<String, RangeInput>,
}

/// Output of `estimate_robustness`, including the engine's meaning statement and model limits.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RobustnessOutput {
	/// Seeded sampling result, including counts, holding share, and the non-probability statement.
	#[serde(flatten)]
	pub robustness: Robustness,
	/// Whether the caller asked for an instrument example.
	pub example: bool,
	/// Inputs, assumptions, and limits at the starting point.
	#[serde(flatten)]
	pub baseline: Baseline,
	/// Upstream flight context, when the caller requested it.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub upstream: Option<UpstreamBaseline>,
}

/// Model context for the upstream flight.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct UpstreamBaseline {
	/// Upstream instrument.
	pub instrument: InstrumentId,
	/// Upstream inputs and assumptions.
	#[serde(flatten)]
	pub baseline: Baseline,
}

/// Inline case document passed to an MCP tool.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InlineCaseInput {
	/// Inline case document JSON text, up to 256 KiB.
	#[schemars(length(max = 262_144))]
	pub json: String,
}

/// Detailed field-level validation error for a case document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ValidationErrorDetail {
	/// Dot/index path of the failing field.
	pub field: String,
	/// Reason the field failed validation.
	pub message: String,
}

/// Output of `validate_case`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ValidateCaseOutput {
	/// Whether the document satisfies every format and physics input check.
	pub valid: bool,
	/// Case slug, present when validation succeeds.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub slug: Option<String>,
	/// Case title, present when validation succeeds.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub title: Option<String>,
	/// Number of sources in the document, present when validation succeeds.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub source_count: Option<usize>,
	/// Number of claims in the document, present when validation succeeds.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub claim_count: Option<usize>,
	/// Failing field path and reason, present when validation fails.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub error: Option<ValidationErrorDetail>,
}

/// Shape of an evaluated claim in a case document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ClaimKind {
	/// Tested by a physics instrument.
	Physics,
	/// Open documentary or physical evidence question.
	Evidence,
}

/// Evaluation result for a single claim inside a case document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EvaluatedClaim {
	/// Stable claim identifier.
	pub id: String,
	/// Reported claim statement.
	pub statement: String,
	/// Whether the claim is a physics check or an evidence question.
	pub kind: ClaimKind,
	/// Resulting verdict (`cant_tell` for evidence questions).
	pub verdict: Verdict,
	/// One-line summary from the physics engine or the open evidence question.
	pub summary: String,
	/// Instrument identifier, present for physics claims.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub instrument: Option<InstrumentId>,
	/// Full engine finding (margins, facts, assumptions, and limits) for physics claims.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub finding: Option<Finding>,
	/// Evidence question, present for evidence claims.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub question: Option<String>,
	/// What evidence would settle the claim, present for evidence claims.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub would_settle: Option<String>,
}

/// Output of `evaluate_case`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EvaluateCaseOutput {
	/// Case slug.
	pub slug: String,
	/// Case title.
	pub title: String,
	/// One-line case summary.
	pub summary: String,
	/// Whether the case uses illustrative values.
	pub illustrative: bool,
	/// Aggregate verdict counts across all claims.
	pub counts: VerdictCounts,
	/// Per-claim verdicts and full physics findings in document order.
	pub claims: Vec<EvaluatedClaim>,
}

/// Summary of one bundled offline case.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BundledCaseEntry {
	/// Case URL slug.
	pub slug: String,
	/// Case display title.
	pub title: String,
	/// One-line summary.
	pub summary: String,
	/// Whether the case uses illustrative numbers.
	pub illustrative: bool,
	/// Number of claims in the case.
	pub claim_count: usize,
	/// Number of sources in the case.
	pub source_count: usize,
	/// MCP resource URI for reading the full JSON document.
	pub resource_uri: String,
}

/// Output of `list_bundled_cases`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BundledCasesOutput {
	/// Offline case documents shipped with this build.
	pub cases: Vec<BundledCaseEntry>,
}

/// Output of `get_case_schema`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CaseSchemaOutput {
	/// Case document format version accepted by this build.
	pub version: u16,
	/// JSON Schema describing `CaseDocument`.
	pub schema: serde_json::Value,
}

/// Input for `create_case_skeleton`.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateCaseSkeletonInput {
	/// Lowercase hyphenated case slug. Defaults to `draft-case`.
	#[serde(default)]
	pub slug: Option<String>,
	/// Case display title. Defaults to `Draft investigation`.
	#[serde(default)]
	pub title: Option<String>,
	/// Optional single-line summary.
	#[serde(default)]
	pub summary: Option<String>,
	/// Question that started the investigation. Supply at most one of `question` or `link`.
	#[serde(default)]
	pub question: Option<String>,
	/// HTTP(S) link that started the investigation. Supply at most one of `question` or `link`.
	#[serde(default)]
	pub link: Option<String>,
	/// Optional physics instrument to pre-populate the first claim with baseline SI inputs.
	#[serde(default)]
	pub instrument: Option<InstrumentId>,
	/// Display label for the main place. Defaults to `Location to be filled in`.
	#[serde(default)]
	pub place_label: Option<String>,
	/// Latitude in decimal degrees (-90 to 90). Defaults to 0.
	#[serde(default)]
	pub lat_deg: Option<f64>,
	/// Longitude in decimal degrees (-180 to 180). Defaults to 0.
	#[serde(default)]
	pub lon_deg: Option<f64>,
}

/// Output of `create_case_skeleton`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CaseSkeletonOutput {
	/// Indicates this skeleton is a draft until sources are verified by a person.
	pub draft: bool,
	/// Guidance on completing and validating the draft document.
	pub note: String,
	/// Valid starter `CaseDocument` ready to be filled in.
	pub document: CaseDocument,
}

/// Input for `server_list_public_cases`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListPublicCasesInput {
	/// Number of cases to skip. Defaults to 0.
	#[serde(default)]
	pub offset: Option<u32>,
	/// Maximum number of cases to return (1 to 50). Defaults to 20.
	#[serde(default)]
	pub limit: Option<u32>,
}

/// Input for `server_get_case`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GetServerCaseInput {
	/// URL slug of the case to retrieve from the configured Plumb server.
	pub slug: String,
}

/// Lists all instruments dynamically from `plumb_engine::catalogue()`.
pub fn list_instruments() -> InstrumentListOutput {
	let instruments = catalogue()
		.into_iter()
		.map(|spec| {
			InstrumentSummary {
				id: spec.id,
				title: spec.title,
				question: spec.question,
				claim: spec.claim,
				input_count: spec.inputs.len(),
				limits: spec.limits,
			}
		})
		.collect();
	InstrumentListOutput { instruments }
}

/// Describes one instrument, optionally applying a vehicle preset from `plumb_engine::vehicles`.
///
/// # Errors
///
/// Returns [`CliError::InvalidArgument`] if an unknown vehicle preset identifier is supplied.
pub fn describe_instrument(input: &DescribeInstrumentInput) -> Result<DescribeInstrumentOutput> {
	let (spec, vehicle_preset) = match &input.vehicle {
		Some(preset_id) => {
			let preset = vehicles::preset(preset_id).ok_or_else(|| {
				let available = vehicles::presets()
					.into_iter()
					.map(|item| item.id)
					.collect::<Vec<_>>()
					.join(", ");
				CliError::InvalidArgument(format!(
					"unknown vehicle preset \"{preset_id}\"; available presets: {available}"
				))
			})?;
			let id = preset.id.clone();
			(preset.describe(input.instrument), Some(id))
		}
		None => (describe(input.instrument), None),
	};

	Ok(DescribeInstrumentOutput {
		spec,
		vehicle_preset,
	})
}

/// Evaluates an instrument from caller-supplied or explicitly requested example inputs.
///
/// # Errors
///
/// Returns an error naming any missing or invalid input.
pub fn evaluate_instrument(input: &EvaluateInput) -> Result<EvaluateOutput> {
	let spec = describe(input.instrument);
	require_inputs(&spec, &input.inputs, input.example, "inputs")?;
	Ok(EvaluateOutput {
		example: input.example,
		finding: evaluate_with(&spec, &input.inputs)?,
	})
}

/// Finds the break point for one input, paired with the instrument's baseline assumptions and limits.
///
/// # Errors
///
/// Returns [`CliError::Engine`] if the key is unknown or the baseline inputs are rejected.
pub fn find_break_point(input: &BreakPointInput) -> Result<BreakPointOutput> {
	let spec = describe(input.instrument);
	require_inputs(&spec, &input.inputs, input.example, "inputs")?;
	if !spec.inputs.iter().any(|spec| spec.key == input.key) {
		return Err(invalid(
			"key",
			format!("unknown instrument input {}", input.key),
		));
	}
	if input.plausible.is_none() && !input.example {
		return Err(invalid(
			"plausible",
			"supply a plausible range for the input being varied",
		));
	}
	if input
		.plausible
		.is_some_and(|range| !Span::from(range).is_ordered())
	{
		return Err(invalid("plausible", "expected low <= likely <= high"));
	}
	if input.reported.is_some_and(|value| !value.is_finite()) {
		return Err(invalid("reported", "expected a finite SI value"));
	}
	let baseline = evaluate_with(&spec, &input.inputs)?;
	let request = BreakPointRequest {
		instrument: input.instrument,
		inputs: input.inputs.clone(),
		key: input.key.clone(),
		goal: input.goal,
		reported: input.reported.or_else(|| input.inputs.get(&input.key)),
		plausible: input.plausible.map(Span::from),
	};
	let bp = break_point(&request)?;
	Ok(BreakPointOutput {
		break_point: bp,
		example: input.example,
		baseline: Baseline::from(baseline),
	})
}

/// Samples open inputs across their plausible ranges and returns robustness statistics with limits.
///
/// # Errors
///
/// Returns [`CliError::Engine`] if the request parameters or ranges are rejected by the engine.
pub fn estimate_robustness(input: &RobustnessInput) -> Result<RobustnessOutput> {
	if !(1..=MAX_SAMPLES).contains(&input.samples) {
		return Err(invalid("samples", format!("expected 1 to {MAX_SAMPLES}")));
	}
	let spec = describe(input.instrument);
	let inputs = sampling_inputs(
		&spec,
		&input.inputs,
		&input.ranges,
		input.vary.as_deref(),
		input.example,
		"",
	)?;
	let upstream = input
		.upstream
		.as_ref()
		.map(|upstream| {
			let spec = describe(upstream.instrument);
			let inputs = sampling_inputs(
				&spec,
				&upstream.inputs,
				&upstream.ranges,
				upstream.vary.as_deref(),
				input.example,
				"upstream.",
			)?;
			let output = UpstreamBaseline {
				instrument: upstream.instrument,
				baseline: sampling_baseline(&spec, &inputs)?,
			};
			let request = UpstreamRequest {
				instrument: upstream.instrument,
				inputs,
				vary: upstream.vary.clone(),
				ranges: engine_ranges(&upstream.ranges),
			};
			Ok::<_, CliError>((request, output))
		})
		.transpose()?;
	let (upstream_request, upstream_output) = upstream.unzip();
	let mut baseline = sampling_baseline(&spec, &inputs)?;
	// Use the engine's request decoder so new engine controls can supply their own defaults.
	let mut request: RobustnessRequest = serde_json::from_value(serde_json::json!({
		"instrument": input.instrument,
		"inputs": inputs,
		"vary": input.vary,
		"ranges": input.ranges,
		"samples": input.samples,
		"seed": input.seed,
		"upstream": upstream_request,
	}))?;
	let has_spread = sampling_has_spread(
		&spec,
		&request.inputs,
		request.vary.as_deref(),
		&request.ranges,
	) || request.upstream.as_ref().is_some_and(|upstream| {
		sampling_has_spread(
			&describe(upstream.instrument),
			&upstream.inputs,
			upstream.vary.as_deref(),
			&upstream.ranges,
		)
	});
	if !has_spread {
		// One draw still validates the ranges and records any single-value overrides.
		request.samples = 1;
	}
	let mut result = robustness(&request)?;
	if result.varied.iter().any(|input| input.range.is_spread()) {
		baseline.assumptions.push(Assumption {
			key: None,
			text: "Each varied value follows a triangular distribution that peaks at the central value of its range.".to_owned(),
		});
	} else {
		result.samples = 0;
		result.counts = plumb_engine::analysis::VerdictCounts::default();
		result.share_of_samples_holding = None;
		result.share_of_samples_holding_comfortably = None;
		NO_VARIATION.clone_into(&mut result.summary);
		"Robustness requires a range of possible values for at least one input."
			.clone_into(&mut result.meaning);
	}
	Ok(RobustnessOutput {
		robustness: result,
		example: input.example,
		baseline,
		upstream: upstream_output,
	})
}

fn sampling_has_spread(
	spec: &InstrumentSpec,
	fixed: &Inputs,
	vary: Option<&[String]>,
	ranges: &BTreeMap<String, Span>,
) -> bool {
	spec.inputs.iter().any(|input| {
		if let Some(range) = ranges.get(&input.key) {
			return range.is_spread();
		}
		let selected = vary.map_or_else(
			|| input.role == InputRole::Quantity && fixed.get(&input.key).is_none(),
			|keys| keys.contains(&input.key),
		);
		selected && input.plausible.is_spread()
	})
}

fn invalid(field: impl Into<String>, message: impl Into<String>) -> CliError {
	plumb_shared::validation::InvalidField::new(field, message).into()
}

fn require_inputs(
	spec: &InstrumentSpec,
	inputs: &Inputs,
	example: bool,
	field: &str,
) -> Result<()> {
	for key in inputs.0.keys() {
		if !spec.inputs.iter().any(|input| &input.key == key) {
			return Err(invalid(
				format!("{field}.{key}"),
				"unknown instrument input",
			));
		}
	}
	if !example {
		let missing: Vec<_> = spec
			.inputs
			.iter()
			.filter(|input| inputs.get(&input.key).is_none())
			.map(|input| input.key.as_str())
			.collect();
		if !missing.is_empty() {
			return Err(invalid(
				field,
				format!("missing SI inputs: {}", missing.join(", ")),
			));
		}
	}
	Ok(())
}

fn sampling_inputs(
	spec: &InstrumentSpec,
	fixed: &Inputs,
	ranges: &BTreeMap<String, RangeInput>,
	vary: Option<&[String]>,
	example: bool,
	prefix: &str,
) -> Result<Inputs> {
	for (key, range) in ranges {
		if !spec.inputs.iter().any(|input| &input.key == key) {
			return Err(invalid(
				format!("{prefix}ranges.{key}"),
				"unknown instrument input",
			));
		}
		if !Span::from(*range).is_ordered() {
			return Err(invalid(
				format!("{prefix}ranges.{key}"),
				"expected low <= likely <= high",
			));
		}
	}
	for key in vary.into_iter().flatten() {
		if !spec.inputs.iter().any(|input| &input.key == key) {
			return Err(invalid(
				format!("{prefix}vary"),
				format!("unknown instrument input {key}"),
			));
		}
		if !example && !ranges.contains_key(key) {
			return Err(invalid(
				format!("{prefix}ranges.{key}"),
				"missing range for varied input",
			));
		}
	}
	let mut inputs = fixed.clone();
	for (key, range) in ranges {
		if inputs.get(key).is_none() {
			inputs.set(key, range.likely);
		}
	}
	require_inputs(spec, &inputs, example, &format!("{prefix}inputs"))?;
	Ok(inputs)
}

fn engine_ranges(ranges: &BTreeMap<String, RangeInput>) -> BTreeMap<String, Span> {
	ranges
		.iter()
		.map(|(key, range)| (key.clone(), Span::from(*range)))
		.collect()
}

impl From<Finding> for Baseline {
	fn from(finding: Finding) -> Self {
		Self {
			inputs: finding.inputs,
			defaulted: finding.defaulted,
			assumptions: finding.assumptions,
			limits: finding.limits,
			baseline_error: None,
		}
	}
}

fn sampling_baseline(spec: &InstrumentSpec, inputs: &Inputs) -> Result<Baseline> {
	match evaluate_with(spec, inputs) {
		Ok(finding) => Ok(finding.into()),
		Err(error @ plumb_engine::EngineError::Inconsistent { .. }) => {
			let mut resolved = inputs.clone();
			let mut defaulted = Vec::new();
			for input in &spec.inputs {
				if resolved.get(&input.key).is_none() {
					resolved.set(&input.key, input.default_value());
					defaulted.push(input.key.clone());
				}
			}
			Ok(Baseline {
				inputs: resolved,
				defaulted,
				assumptions: vec![Assumption {
					key: None,
					text: "The starting combination could not be evaluated. Model assumptions can differ between combinations that the instrument can evaluate.".to_owned(),
				}],
				limits: spec.limits.clone(),
				baseline_error: Some(error.to_string()),
			})
		}
		Err(error) => Err(error.into()),
	}
}

/// Validates case JSON, naming the first failing field when validation fails.
///
/// # Errors
///
/// Document validation failures are carried in the returned [`ValidateCaseOutput`].
pub fn validate_case(raw: &str) -> ValidateCaseOutput {
	match admitted_case(raw) {
		Ok(document) => {
			ValidateCaseOutput {
				valid: true,
				slug: Some(document.slug),
				title: Some(document.title),
				source_count: Some(document.sources.len()),
				claim_count: Some(document.claims.len()),
				error: None,
			}
		}
		Err(invalid) => {
			ValidateCaseOutput {
				valid: false,
				slug: None,
				title: None,
				source_count: None,
				claim_count: None,
				error: Some(ValidationErrorDetail {
					field: invalid.field,
					message: invalid.message,
				}),
			}
		}
	}
}

/// Validates a case document and evaluates every physics claim with the current engine.
///
/// # Errors
///
/// Returns [`CliError::Validation`] if the case document fails validation,
/// or [`CliError::Engine`] if an instrument rejects a claim's inputs.
pub fn evaluate_case(raw: &str) -> Result<EvaluateCaseOutput> {
	let document = admitted_case(raw)?;
	let mut counts = VerdictCounts::default();
	let mut claims = Vec::with_capacity(document.claims.len());

	for claim in document.claims {
		match claim.check {
			ClaimCheck::Physics(check) => {
				let finding = check.finding()?;
				counts.add(finding.verdict);
				claims.push(EvaluatedClaim {
					id: claim.id,
					statement: claim.statement,
					kind: ClaimKind::Physics,
					verdict: finding.verdict,
					summary: finding.summary.clone(),
					instrument: Some(check.instrument),
					finding: Some(finding),
					question: None,
					would_settle: None,
				});
			}
			ClaimCheck::Evidence(check) => {
				counts.add(Verdict::CantTell);
				claims.push(EvaluatedClaim {
					id: claim.id,
					statement: claim.statement,
					kind: ClaimKind::Evidence,
					verdict: Verdict::CantTell,
					summary: check.question.clone(),
					instrument: None,
					finding: None,
					question: Some(check.question),
					would_settle: Some(check.would_settle),
				});
			}
		}
	}

	Ok(EvaluateCaseOutput {
		slug: document.slug,
		title: document.title,
		summary: document.summary,
		illustrative: document.illustrative,
		counts,
		claims,
	})
}

fn admitted_case(raw: &str) -> plumb_shared::validation::Result<CaseDocument> {
	let document = CaseDocument::from_json(raw)?;
	document.validate_explainer_rendering()?;
	Ok(document)
}

pub(crate) fn bundled_documents() -> Result<Vec<CaseDocument>> {
	// The workspace validates these embedded files in plumb_shared's tests.
	// Resource discovery only needs their data and does not run their physics.
	BUNDLED_CASES
		.iter()
		.map(|json| Ok(serde_json::from_str(json)?))
		.collect()
}

/// Lists all bundled offline cases from the shared case registry.
///
/// # Errors
///
/// Returns [`CliError::Json`] if a bundled document cannot be decoded.
pub fn list_bundled_cases() -> Result<BundledCasesOutput> {
	let cases = bundled_documents()?
		.into_iter()
		.map(|document| {
			let resource_uri = format!("plumb://cases/{}", document.slug);
			BundledCaseEntry {
				slug: document.slug,
				title: document.title,
				summary: document.summary,
				illustrative: document.illustrative,
				claim_count: document.claims.len(),
				source_count: document.sources.len(),
				resource_uri,
			}
		})
		.collect();
	Ok(BundledCasesOutput { cases })
}

/// Generates the JSON Schema for [`CaseDocument`] at run time.
///
/// # Panics
///
/// Never panics for the derived [`CaseDocument`] schema.
pub fn get_case_schema() -> CaseSchemaOutput {
	let schema = schemars::schema_for!(CaseDocument);
	let value = serde_json::to_value(schema).unwrap_or(serde_json::Value::Null);
	CaseSchemaOutput {
		version: CASE_VERSION,
		schema: value,
	}
}

/// Creates a validated starter [`CaseDocument`] skeleton ready to be filled in.
///
/// # Errors
///
/// Returns [`CliError::InvalidArgument`] if both `question` and `link` are supplied,
/// or [`CliError::Validation`] if supplied metadata (such as `slug`, coordinates, or URL) fails validation.
pub fn create_case_skeleton(input: &CreateCaseSkeletonInput) -> Result<CaseSkeletonOutput> {
	if input.question.is_some() && input.link.is_some() {
		return Err(CliError::InvalidArgument(
			"supply either question or link, not both".to_owned(),
		));
	}

	let slug = input
		.slug
		.clone()
		.unwrap_or_else(|| "draft-case".to_owned());
	let title = input
		.title
		.clone()
		.unwrap_or_else(|| "Draft investigation".to_owned());
	if title.contains(['\r', '\n']) {
		return Err(invalid("title", "expected a single line"));
	}
	let summary = input
		.summary
		.clone()
		.unwrap_or_else(|| format!("Draft case skeleton for {title}."));
	let prompt = if let Some(url) = &input.link {
		Prompt::Link { url: url.clone() }
	} else {
		let text = input.question.clone().unwrap_or_else(|| {
			format!("Does the reported account in \"{title}\" fit physics and evidence?")
		});
		Prompt::Question { text }
	};

	let place = Place {
		label: input
			.place_label
			.clone()
			.unwrap_or_else(|| "Location to be filled in".to_owned()),
		point: Point {
			lat_deg: input.lat_deg.unwrap_or(0.0),
			lon_deg: input.lon_deg.unwrap_or(0.0),
		},
	};
	let now = Utc::now();
	let source_id = "source-1".to_owned();
	let source = CaseSource {
		id: source_id.clone(),
		kind: SourceKind::Article,
		url: input.link.clone(),
		title: "Replace with primary source title".to_owned(),
		site: None,
		author: None,
		published_at: None,
		excerpt: Some(
			"Replace with an exact quotation supporting the reported figures.".to_owned(),
		),
		retrieved_at: now,
		content_sha256: None,
	};

	let mut sources = vec![source];
	let claim = match input.instrument {
		Some(instrument_id) => {
			sources.push(example_source(instrument_id, now));
			build_physics_claim(instrument_id, &source_id, place.clone(), now)
		}
		None => build_evidence_claim(&source_id, place.clone(), now),
	};
	let (hypotheses, evidence, unknowns) = default_case_sections(&source_id);

	let document = CaseDocument {
		version: MIN_CASE_VERSION,
		slug,
		title,
		summary,
		prompt,
		illustrative: true,
		place,
		time: Some(EventTime {
			start: now,
			end: None,
		}),
		sources,
		claims: vec![claim],
		hypotheses,
		evidence: evidence.into(),
		unknowns,
		authors: Vec::new(),
		ledger: None,
		precedents: None,
		walkthrough: None,
		explainers: Vec::new(),
	};

	document.validate()?;

	Ok(CaseSkeletonOutput {
		draft: true,
		note: "Draft skeleton only. Replace placeholder sources, claims, and SI inputs with cited values, clear illustrative once real sourced numbers are entered, and run validate_case before sharing with a reviewer.".to_owned(),
		document,
	})
}

/// Lists public cases from a configured Plumb server.
///
/// # Errors
///
/// Returns [`CliError::Validation`] on invalid pagination or [`CliError::Server`] on RPC failure.
pub async fn list_public_cases(
	client: &ServerClient,
	input: &ListPublicCasesInput,
) -> Result<Page<CaseSummary>> {
	let defaults = PageRequest::default();
	let page = PageRequest {
		offset: input.offset.unwrap_or(defaults.offset),
		limit: input.limit.unwrap_or(defaults.limit),
	};
	client.list_public_cases(page).await
}

/// Fetches one case and its server-computed findings from a configured Plumb server.
///
/// # Errors
///
/// Returns [`CliError::Validation`] on an invalid slug or [`CliError::Server`] on RPC failure.
pub async fn get_server_case(
	client: &ServerClient,
	input: &GetServerCaseInput,
) -> Result<CaseDetail> {
	client.get_case(&input.slug).await
}

/// Parses an [`InstrumentId`] string dynamically via `plumb_engine`.
///
/// # Errors
///
/// Returns a validation error if the identifier is not in the engine catalogue.
pub fn parse_instrument_id(raw: &str) -> Result<InstrumentId> {
	InstrumentId::from_str(raw)
		.map_err(|_| invalid("instrument", format!("unknown instrument {raw:?}")))
}

fn example_source(instrument: InstrumentId, now: chrono::DateTime<Utc>) -> CaseSource {
	CaseSource {
		id: EXAMPLE_SOURCE_ID.to_owned(),
		kind: SourceKind::Measurement,
		url: None,
		title: format!("{instrument} engine example values"),
		site: None,
		author: None,
		published_at: None,
		excerpt: Some("Values from the instrument's example. Replace with measurements or labelled estimates for the case.".to_owned()),
		retrieved_at: now,
		content_sha256: None,
	}
}

fn build_physics_claim(
	instrument_id: InstrumentId,
	source_id: &str,
	place: Place,
	now: chrono::DateTime<Utc>,
) -> Claim {
	let spec = describe(instrument_id);
	let mut inputs = Inputs::new();
	let mut assumptions = BTreeMap::new();
	let mut dials = Vec::new();

	for input_spec in &spec.inputs {
		inputs.set(&input_spec.key, input_spec.default_value());
		assumptions.insert(
			input_spec.key.clone(),
			InputAssumption {
				reported: None,
				plausible: input_spec.plausible,
				source_ids: vec![EXAMPLE_SOURCE_ID.to_owned()],
			},
		);
		if input_spec.role == InputRole::Quantity && dials.len() < 4 {
			dials.push(input_spec.key.clone());
		}
	}

	Claim {
		id: "claim-1".to_owned(),
		statement: format!("Replace with the reported claim tested by {instrument_id}."),
		source_ids: vec![source_id.to_owned()],
		place,
		time: Some(EventTime {
			start: now,
			end: None,
		}),
		check: ClaimCheck::Physics(PhysicsCheck {
			instrument: instrument_id,
			inputs,
			assumptions,
			dials,
		}),
	}
}

fn build_evidence_claim(source_id: &str, place: Place, now: chrono::DateTime<Utc>) -> Claim {
	Claim {
		id: "claim-1".to_owned(),
		statement: "Replace with one distinct reported claim.".to_owned(),
		source_ids: vec![source_id.to_owned()],
		place,
		time: Some(EventTime {
			start: now,
			end: None,
		}),
		check: ClaimCheck::Evidence(EvidenceCheck {
			question: "Replace with the specific question this claim raises.".to_owned(),
			would_settle: "Replace with the primary record or measurement that would settle it."
				.to_owned(),
		}),
	}
}

fn default_case_sections(source_id: &str) -> (Vec<Hypothesis>, Vec<Evidence>, Vec<Unknown>) {
	let mut fits = BTreeMap::new();
	fits.insert("reported-account".to_owned(), Fit::SaysNothing);
	fits.insert("alternative-account".to_owned(), Fit::SaysNothing);

	let hypotheses = vec![
		Hypothesis {
			id: "reported-account".to_owned(),
			title: "Reported account".to_owned(),
			description: "Replace with a plain summary of the reported explanation.".to_owned(),
		},
		Hypothesis {
			id: "alternative-account".to_owned(),
			title: "Alternative explanation".to_owned(),
			description: "Replace with a competing explanation to weigh against the observations."
				.to_owned(),
		},
	];
	let evidence = vec![Evidence {
		text: "Replace with a documented observation from the cited sources.".to_owned(),
		source_ids: vec![source_id.to_owned()],
		fits,
	}];
	let unknowns = vec![Unknown {
		question: "Replace with an open factual question that cannot yet be verified.".to_owned(),
		would_settle: "Replace with the evidence or measurement that would settle it.".to_owned(),
		held_by: vec!["Replace with who might hold the record".to_owned()],
		claim_ids: vec!["claim-1".to_owned()],
	}];
	(hypotheses, evidence, unknowns)
}
