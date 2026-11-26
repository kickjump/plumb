//! Versioned documents for published and offline cases.

#[cfg(feature = "case-renderer")]
mod explainer;
mod json;
mod sections;
mod validate;
mod validate_sections;

use std::collections::BTreeMap;
use std::collections::BTreeSet;

use chrono::DateTime;
use chrono::Utc;
#[cfg(feature = "case-renderer")]
pub use explainer::case_explainer_renderer;
pub use json::CASE_JSON_LIMIT;
pub use json::CaseDecodeError;
use plumb_engine::Finding;
use plumb_engine::Inputs;
use plumb_engine::InstrumentId;
use plumb_engine::Span;
use schemars::JsonSchema;
pub use sections::*;
use serde::Deserialize;
use serde::Serialize;

use crate::validation::InvalidField;
use crate::validation::Result;

/// Earliest version of the case format still accepted unchanged by this build.
pub const MIN_CASE_VERSION: u16 = 1;

/// Current version of the case format accepted by this build.
pub const CASE_VERSION: u16 = 2;

/// Documents shipped with this build, usable without a server.
pub const BUNDLED_CASES: &[&str] = &[include_str!("../../cases/starship-flight-15.json")];

/// Longitude and latitude on Earth, in decimal degrees.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Point {
	/// Latitude from −90 (south pole) to 90 (north pole).
	pub lat_deg: f64,
	/// Longitude from −180 to 180, positive east.
	pub lon_deg: f64,
}

/// A named point the event or claim concerns.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Place {
	/// The name users see alongside the mapped point.
	pub label: String,
	/// The point on Earth the label describes.
	pub point: Point,
}

/// An instant or interval, with its times in UTC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EventTime {
	/// The event time or beginning of the interval.
	pub start: DateTime<Utc>,
	/// The end of the interval, when known.
	pub end: Option<DateTime<Utc>>,
}

/// The question or page that started a case.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Prompt {
	/// A question someone asked.
	Question {
		/// The question as asked.
		text: String,
	},
	/// A web page someone submitted.
	Link {
		/// The submitted HTTP(S) address.
		url: String,
	},
}

// Declare the wire fields once while keeping unchecked field decoding private.
macro_rules! case_document {
	($( $(#[$attr:meta])* pub $field:ident: $ty:ty, )*) => {
		/// A complete editorial case. Visibility and release records belong to the store.
		#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
		#[serde(deny_unknown_fields)]
		pub struct CaseDocument {
			$( $(#[$attr])* pub $field: $ty, )*
		}

		#[derive(Deserialize)]
		#[serde(remote = "CaseDocument", deny_unknown_fields)]
		struct CaseFields {
			$( $(#[$attr])* $field: $ty, )*
		}
	};
}

case_document! {
	/// Format version: 1 for core cases, 2 when extended investigation sections are present.
	pub version: u16,
	/// Stable, URL-safe case identifier.
	pub slug: String,
	/// Display title.
	pub title: String,
	/// One-line description for a case list.
	pub summary: String,
	/// What someone asked or linked.
	pub prompt: Prompt,
	/// Whether the case uses illustrative numbers.
	pub illustrative: bool,
	/// The main place covered by the case.
	pub place: Place,
	/// When the main event happened, if known.
	pub time: Option<EventTime>,
	/// The reports and observations cited by the case.
	pub sources: Vec<CaseSource>,
	/// Statements under examination, in display order.
	pub claims: Vec<Claim>,
	/// Competing accounts of the event, in matrix column order.
	pub hypotheses: Vec<Hypothesis>,
	/// Observations and what they establish for every hypothesis, in matrix row order.
	pub evidence: EvidenceRows,
	/// Outstanding factual questions, in display order.
	pub unknowns: Vec<Unknown>,
	/// Declared authors. The store does not use these bylines as proof of identity.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub authors: Vec<Author>,
	/// Who gained, lost, and acted under each explanation (motive is not proof).
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub ledger: Option<BenefitsLedger>,
	/// Illustrative historical precedents in both directions.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub precedents: Option<PrecedentSet>,
	/// Narrated, camera-directed globe walkthrough stored as pure data.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub walkthrough: Option<Walkthrough>,
	/// Agent-written interactive explainers in `leptoskit_agent_ui` markup.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub explainers: Vec<Explainer>,
}

impl CaseDocument {
	/// Returns `true` when any version 2 investigation section is populated.
	pub fn has_extended_sections(&self) -> bool {
		!self.authors.is_empty()
			|| self.ledger.is_some()
			|| self.precedents.is_some()
			|| self.walkthrough.is_some()
			|| !self.explainers.is_empty()
			|| self.evidence.rows().any(|row| row.id.is_some())
	}
}

/// The kind of reporting or observation a citation points to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
	/// A published article.
	Article,
	/// A post or thread.
	Post,
	/// Video footage or a video report.
	Video,
	/// A statement issued by a relevant authority.
	OfficialStatement,
	/// A recorded measurement.
	Measurement,
}

/// One citation inside a case.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CaseSource {
	/// Identifier unique among the case's sources.
	pub id: String,
	/// The kind of source cited.
	pub kind: SourceKind,
	/// HTTP(S) address, when the source is online.
	pub url: Option<String>,
	/// Title or short citation label.
	pub title: String,
	/// Name of the publication or site, when known.
	pub site: Option<String>,
	/// Author or organisation, when known.
	pub author: Option<String>,
	/// Publication time, when known.
	pub published_at: Option<DateTime<Utc>>,
	/// A brief excerpt from the source.
	pub excerpt: Option<String>,
	/// When the source was consulted.
	pub retrieved_at: DateTime<Utc>,
	/// Hexadecimal SHA-256 of the retrieved content, when available.
	pub content_sha256: Option<String>,
}

/// A statement as reported and how the case investigates it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Claim {
	/// Identifier unique within the case. Preserve it across revisions.
	pub id: String,
	/// The reported claim, in one sentence.
	pub statement: String,
	/// Sources that make the claim, by source ID.
	pub source_ids: Vec<String>,
	/// Where the claim applies.
	pub place: Place,
	/// When the claim applies, when known.
	pub time: Option<EventTime>,
	/// The instrument or evidence that can address the claim.
	pub check: ClaimCheck,
}

/// How the claim can be checked.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ClaimCheck {
	/// The engine can test this part of the claim.
	Physics(PhysicsCheck),
	/// Documentary or physical evidence is needed to settle the claim.
	Evidence(EvidenceCheck),
}

/// The assumptions a case sends to a physics instrument.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PhysicsCheck {
	/// Instrument ID from the engine catalogue.
	pub instrument: InstrumentId,
	/// Baseline values in SI. Optional evidence bounds may be left unknown.
	pub inputs: Inputs,
	/// Reported values, plausible ranges and citations by instrument input key.
	pub assumptions: BTreeMap<String, InputAssumption>,
	/// Input keys offered as dials, in presentation order.
	pub dials: Vec<String>,
}

impl PhysicsCheck {
	/// Computes a baseline finding with the current engine.
	///
	/// # Errors
	///
	/// Returns an engine error if the instrument refuses the inputs.
	pub fn finding(&self) -> plumb_engine::error::Result<Finding> {
		plumb_engine::evaluate(self.instrument, &self.inputs)
	}
}

/// What the report and the evidence say about one input.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InputAssumption {
	/// The reported value in SI, when the sources provide one.
	pub reported: Option<f64>,
	/// Low, most likely, and high values in SI supported by the cited sources.
	pub plausible: Span,
	/// IDs of the sources supporting the reported value or plausible range.
	pub source_ids: Vec<String>,
}

/// An open evidence question attached to a claim.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EvidenceCheck {
	/// The question the case still needs to answer.
	pub question: String,
	/// Evidence that would settle the question.
	pub would_settle: String,
}

/// One competing explanation in the evidence matrix.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Hypothesis {
	/// Identifier unique among this case's hypotheses.
	pub id: String,
	/// Short name for the explanation.
	pub title: String,
	/// How the explanation accounts for the event.
	pub description: String,
}

/// How an observation relates to an explanation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Fit {
	/// The observation fits the explanation.
	Fits,
	/// The observation conflicts with the explanation.
	DoesNotFit,
	/// The observation says nothing about this explanation.
	SaysNothing,
}

/// A piece of evidence and its fit with each hypothesis.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Evidence {
	/// Description of the observation.
	pub text: String,
	/// Supporting sources, by source ID.
	pub source_ids: Vec<String>,
	/// One judgement per hypothesis, keyed by hypothesis ID.
	pub fits: BTreeMap<String, Fit>,
}

/// Evidence with the stable identifier introduced in version 2.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IdentifiedEvidence {
	/// Stable within the case. Older rows may omit it.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub id: Option<String>,
	/// The observation and its relation to the hypotheses.
	#[serde(flatten)]
	pub observation: Evidence,
}

/// Matrix rows in display order. Existing UI code can still read observations directly.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct EvidenceRows(Vec<IdentifiedEvidence>);

impl EvidenceRows {
	/// The number of observations.
	pub fn len(&self) -> usize {
		self.0.len()
	}

	/// Whether there are no observations.
	pub fn is_empty(&self) -> bool {
		self.0.is_empty()
	}

	/// The observations in display order.
	pub fn iter(&self) -> impl Iterator<Item = &Evidence> {
		self.into_iter()
	}

	/// The observations with their stable IDs, in display order.
	pub fn rows(&self) -> impl Iterator<Item = &IdentifiedEvidence> {
		self.0.iter()
	}

	/// Removes an observation from the display order.
	///
	/// # Panics
	///
	/// Panics when `index` is outside the matrix.
	pub fn remove(&mut self, index: usize) -> Evidence {
		self.0.remove(index).observation
	}
}

impl From<Vec<Evidence>> for EvidenceRows {
	fn from(observations: Vec<Evidence>) -> Self {
		Self(
			observations
				.into_iter()
				.map(|observation| {
					IdentifiedEvidence {
						id: None,
						observation,
					}
				})
				.collect(),
		)
	}
}

impl<'a> IntoIterator for &'a EvidenceRows {
	type IntoIter = std::iter::Map<
		std::slice::Iter<'a, IdentifiedEvidence>,
		fn(&'a IdentifiedEvidence) -> &'a Evidence,
	>;
	type Item = &'a Evidence;

	fn into_iter(self) -> Self::IntoIter {
		self.0.iter().map(|row| &row.observation)
	}
}

impl std::ops::Index<usize> for EvidenceRows {
	type Output = Evidence;

	fn index(&self, index: usize) -> &Self::Output {
		&self.0[index].observation
	}
}

impl std::ops::IndexMut<usize> for EvidenceRows {
	fn index_mut(&mut self, index: usize) -> &mut Self::Output {
		&mut self.0[index].observation
	}
}

/// An unresolved question and how it might be answered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Unknown {
	/// The open question.
	pub question: String,
	/// Evidence needed to answer it.
	pub would_settle: String,
	/// People or organisations that might have the evidence.
	pub held_by: Vec<String>,
	/// IDs of claims this answer could affect.
	pub claim_ids: Vec<String>,
}

/// Parses and validates all bundled documents, including slug uniqueness.
///
/// # Errors
///
/// Returns the first invalid document or duplicate slug, with its position in the bundle.
pub fn bundled_cases() -> Result<Vec<CaseDocument>> {
	let mut slugs = BTreeSet::new();
	let mut cases = Vec::with_capacity(BUNDLED_CASES.len());

	for (index, json) in BUNDLED_CASES.iter().enumerate() {
		let document = CaseDocument::from_json(json).map_err(|error| {
			InvalidField::new(format!("bundle[{index}].{}", error.field), error.message)
		})?;

		if !slugs.insert(document.slug.clone()) {
			return Err(InvalidField::new(
				format!("bundle[{index}].slug"),
				"duplicate bundled case slug",
			));
		}

		cases.push(document);
	}

	Ok(cases)
}
