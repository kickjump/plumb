//! Shared operations backing both the `plumb` CLI and the MCP server.
//!
//! Every CLI command with `--json` serializes the exact same output type
//! returned in `structuredContent` by its corresponding MCP tool.

use std::collections::BTreeMap;
use std::fs;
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
use plumb_engine::evaluate;
use plumb_engine::instrument::evaluate_with;
use plumb_engine::robustness;
use plumb_engine::vehicles;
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
use plumb_shared::case::PhysicsCheck;
use plumb_shared::case::Place;
use plumb_shared::case::Point;
use plumb_shared::case::Prompt;
use plumb_shared::case::SourceKind;
use plumb_shared::case::Unknown;
use plumb_shared::case::bundled_cases;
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

/// Empty parameter object for tools that take no inputs.
#[derive(Debug, Default, Clone, Serialize, Deserialize, JsonSchema)]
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
pub struct EvaluateInput {
	/// Instrument identifier from `list_instruments`.
	pub instrument: InstrumentId,
	/// SI input values keyed by input name. Omitted keys use the instrument's baseline default.
	#[serde(default)]
	pub inputs: Inputs,
}

/// Input for `find_break_point`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BreakPointInput {
	/// Instrument identifier from `list_instruments`.
	pub instrument: InstrumentId,
	/// Baseline SI input values. Omitted keys use the instrument's baseline default.
	#[serde(default)]
	pub inputs: Inputs,
	/// Input key to vary while searching for a verdict crossing.
	pub key: String,
	/// Target verdict change to search for. Defaults to `breaks`.
	#[serde(default = "default_break_goal")]
	pub goal: BreakGoal,
	/// Optional reported SI value to measure change against.
	#[serde(default)]
	pub reported: Option<f64>,
	/// Optional plausible range in SI units, overriding the instrument default.
	#[serde(default)]
	pub plausible: Option<Span>,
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
	/// Baseline assumptions recorded at the starting inputs.
	pub assumptions: Vec<Assumption>,
	/// Stated limits of the instrument's physical model.
	pub limits: Vec<String>,
}

/// Input for `estimate_robustness`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RobustnessInput {
	/// Instrument identifier from `list_instruments`.
	pub instrument: InstrumentId,
	/// Fixed SI input values held constant across samples.
	#[serde(default)]
	pub inputs: Inputs,
	/// Specific input keys to sample instead of all open quantities with spread.
	#[serde(default)]
	pub vary: Option<Vec<String>>,
	/// Replacement plausible ranges keyed by input name.
	#[serde(default)]
	pub ranges: BTreeMap<String, Span>,
	/// Number of samples to draw, between 1 and 100000. Defaults to 1000.
	#[serde(default = "default_samples")]
	pub samples: u32,
	/// Deterministic PRNG seed. Defaults to 0.
	#[serde(default)]
	pub seed: u64,
	/// Optional upstream flight instrument to sample first and carry forward.
	#[serde(default)]
	pub upstream: Option<UpstreamRequest>,
}

const fn default_samples() -> u32 {
	1000
}

/// Output of `estimate_robustness`, including the engine's meaning statement and model limits.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RobustnessOutput {
	/// Seeded sampling result, including counts, holding share, and the non-probability statement.
	#[serde(flatten)]
	pub robustness: Robustness,
	/// Stated limits of the instrument's physical model.
	pub limits: Vec<String>,
}

/// Input for reading a case document from either a file path or raw JSON text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CaseSourceInput {
	/// Path to a case JSON file on disk. Supply either `path` or `json`, not both.
	#[serde(default)]
	pub path: Option<String>,
	/// Inline case document JSON text. Supply either `path` or `json`, not both.
	#[serde(default)]
	pub json: Option<String>,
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

/// Evaluates an instrument with SI inputs and returns the full [`Finding`].
///
/// # Errors
///
/// Returns [`CliError::Engine`] if any input is unknown, non-finite, out of range, or inconsistent.
pub fn evaluate_instrument(input: &EvaluateInput) -> Result<Finding> {
	Ok(evaluate(input.instrument, &input.inputs)?)
}

/// Finds the break point for one input, paired with the instrument's baseline assumptions and limits.
///
/// # Errors
///
/// Returns [`CliError::Engine`] if the key is unknown or the baseline inputs are rejected.
pub fn find_break_point(input: &BreakPointInput) -> Result<BreakPointOutput> {
	let spec = describe(input.instrument);
	let baseline = evaluate_with(&spec, &input.inputs)?;
	let request = BreakPointRequest {
		instrument: input.instrument,
		inputs: input.inputs.clone(),
		key: input.key.clone(),
		goal: input.goal,
		reported: input.reported,
		plausible: input.plausible,
	};
	let bp = break_point(&request)?;
	Ok(BreakPointOutput {
		break_point: bp,
		assumptions: baseline.assumptions,
		limits: spec.limits,
	})
}

/// Samples open inputs across their plausible ranges and returns robustness statistics with limits.
///
/// # Errors
///
/// Returns [`CliError::Engine`] if the request parameters or ranges are rejected by the engine.
pub fn estimate_robustness(input: &RobustnessInput) -> Result<RobustnessOutput> {
	let spec = describe(input.instrument);
	let request = RobustnessRequest {
		instrument: input.instrument,
		inputs: input.inputs.clone(),
		vary: input.vary.clone(),
		ranges: input.ranges.clone(),
		samples: input.samples,
		seed: input.seed,
		upstream: input.upstream.clone(),
	};
	let result = robustness(&request)?;
	Ok(RobustnessOutput {
		robustness: result,
		limits: spec.limits,
	})
}

/// Reads and validates a case document from a file path or inline JSON string.
///
/// # Errors
///
/// Returns an error if the source selection is ambiguous or reading the file fails.
/// Document validation failures are returned inside [`ValidateCaseOutput`] with `valid = false`
/// and the failing field name.
pub fn validate_case(input: &CaseSourceInput) -> Result<ValidateCaseOutput> {
	let raw = read_case_source(input)?;
	match CaseDocument::from_json(&raw) {
		Ok(document) => {
			Ok(ValidateCaseOutput {
				valid: true,
				slug: Some(document.slug),
				title: Some(document.title),
				source_count: Some(document.sources.len()),
				claim_count: Some(document.claims.len()),
				error: None,
			})
		}
		Err(invalid) => {
			Ok(ValidateCaseOutput {
				valid: false,
				slug: None,
				title: None,
				source_count: None,
				claim_count: None,
				error: Some(ValidationErrorDetail {
					field: invalid.field,
					message: invalid.message,
				}),
			})
		}
	}
}

/// Validates a case document and evaluates every physics claim with the current engine.
///
/// # Errors
///
/// Returns [`CliError::Validation`] if the case document fails validation,
/// [`CliError::Engine`] if an instrument rejects a claim's inputs, or [`CliError::Io`] on read failure.
pub fn evaluate_case(input: &CaseSourceInput) -> Result<EvaluateCaseOutput> {
	let raw = read_case_source(input)?;
	let document = CaseDocument::from_json(&raw)?;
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

/// Lists all bundled offline cases discovered at run time from `plumb_shared::case::bundled_cases()`.
///
/// # Errors
///
/// Returns [`CliError::Validation`] if a bundled document fails validation.
pub fn list_bundled_cases() -> Result<BundledCasesOutput> {
	let cases = bundled_cases()?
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

	let claim = match input.instrument {
		Some(instrument_id) => build_physics_claim(instrument_id, &source_id, place.clone(), now),
		None => build_evidence_claim(&source_id, place.clone(), now),
	};
	let (hypotheses, evidence, unknowns) = default_case_sections(&source_id);

	let document = CaseDocument {
		version: CASE_VERSION,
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
		sources: vec![source],
		claims: vec![claim],
		hypotheses,
		evidence,
		unknowns,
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
/// Returns [`CliError::Engine`] if the identifier is not in the engine catalogue.
pub fn parse_instrument_id(raw: &str) -> Result<InstrumentId> {
	Ok(InstrumentId::from_str(raw)?)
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
				reported: input_spec.reported,
				plausible: input_spec.plausible,
				source_ids: vec![source_id.to_owned()],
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

fn read_case_source(input: &CaseSourceInput) -> Result<String> {
	match (&input.path, &input.json) {
		(Some(path), None) => {
			fs::read_to_string(path).map_err(|source| {
				CliError::Io {
					path: path.clone(),
					source,
				}
			})
		}
		(None, Some(json)) => Ok(json.clone()),
		(Some(_), Some(_)) => {
			Err(CliError::InvalidArgument(
				"supply either path or json, not both".to_owned(),
			))
		}
		(None, None) => {
			Err(CliError::InvalidArgument(
				"supply either path to a case file or inline json".to_owned(),
			))
		}
	}
}
