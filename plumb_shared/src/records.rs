//! RPC inputs and read models for Plumb's records.

use std::collections::BTreeMap;

use chrono::DateTime;
use chrono::Utc;
use plumb_engine::Finding;
use plumb_engine::Inputs;
use plumb_engine::Verdict;
use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;
use uuid::Uuid;

use crate::case::CaseDocument;
use crate::case::EventTime;
use crate::case::Place;
use crate::validation::InvalidField;
use crate::validation::{self};

/// A validated page may return up to this many rows.
pub const MAX_PAGE_SIZE: u32 = 50;
/// The furthest a caller can page into a list.
pub const MAX_OFFSET: u32 = 1_000_000;

/// Offset and page size for a list in its documented sort order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PageRequest {
	/// Number of rows to skip.
	pub offset: u32,
	/// Maximum number of rows to return, from 1 to 50.
	pub limit: u32,
}

impl Default for PageRequest {
	fn default() -> Self {
		Self {
			offset: 0,
			limit: 20,
		}
	}
}

impl PageRequest {
	/// Validates the page and returns the SQL offset and look-ahead limit.
	///
	/// # Errors
	///
	/// Returns the offending field if the limit or offset is out of range.
	pub fn window(self) -> validation::Result<(u64, u64)> {
		if !(1..=MAX_PAGE_SIZE).contains(&self.limit) {
			return Err(InvalidField::new(
				"page.limit",
				format!("expected 1 to {MAX_PAGE_SIZE}"),
			));
		}

		if self.offset > MAX_OFFSET {
			return Err(InvalidField::new(
				"page.offset",
				format!("expected at most {MAX_OFFSET}"),
			));
		}

		Ok((u64::from(self.offset), u64::from(self.limit) + 1))
	}
}

/// A bounded list with its continuation, if there is another page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Page<T> {
	/// Items in the requested order.
	pub items: Vec<T>,
	/// Offset to pass in the next request, when available.
	pub next_offset: Option<u32>,
}

/// A page of visible cases. An offset counts stored rows, including skipped cases.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CasePage {
	/// Items and continuation in the standard page shape.
	#[serde(flatten)]
	pub page: Page<CaseSummary>,
	/// Rows in this page that need a newer reader.
	#[serde(default)]
	pub skipped_newer: u32,
}

/// The numbers of claims in each verdict category, computed when read.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct VerdictCounts {
	/// Claims whose models hold under the stated assumptions.
	pub holds: u32,
	/// Claims whose models approach the available margin.
	pub strained: u32,
	/// Claims whose models cross the available margin.
	pub breaks: u32,
	/// Evidence questions and inconclusive physics checks.
	pub cant_tell: u32,
}

impl VerdictCounts {
	/// Adds one engine verdict to the matching category.
	pub fn add(&mut self, verdict: Verdict) {
		let count = match verdict {
			Verdict::Holds => &mut self.holds,
			Verdict::Strained => &mut self.strained,
			Verdict::Breaks => &mut self.breaks,
			Verdict::CantTell => &mut self.cant_tell,
		};
		*count += 1;
	}
}

/// What case cards need to display.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CaseSummary {
	/// URL slug.
	pub slug: String,
	/// Display title.
	pub title: String,
	/// One-line description.
	pub summary: String,
	/// Main place.
	pub place: Place,
	/// Main event time, when known.
	pub time: Option<EventTime>,
	/// Whether the case uses illustrative values.
	pub illustrative: bool,
	/// Whether anyone may read this case.
	pub public: bool,
	/// Verdict counts from the current engine.
	pub verdicts: VerdictCounts,
}

/// The complete case and the results of its physics checks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CaseDetail {
	/// Case content.
	pub document: CaseDocument,
	/// Whether anyone may read this case.
	pub public: bool,
	/// One computed finding per physics claim, indexed by claim ID.
	pub findings: BTreeMap<String, Finding>,
}

/// Where a saved clip came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ClipOrigin {
	/// Web browser extension.
	Extension,
	/// System share sheet.
	ShareSheet,
	/// Field mode.
	Field,
	/// A pasted link.
	Pasted,
}

/// A clip's captured material and the owner's note.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ClipInput {
	/// The saved page's HTTP(S) address.
	pub url: String,
	/// Display title.
	pub title: String,
	/// Name of the site, when known.
	pub site: Option<String>,
	/// Author or organisation, when known.
	pub author: Option<String>,
	/// Publication time, when known.
	pub published_at: Option<DateTime<Utc>>,
	/// A selected quote from the page.
	pub quote: Option<String>,
	/// The clip owner's annotation.
	pub note: Option<String>,
	/// How it was captured.
	pub origin: ClipOrigin,
	/// The folder in which the owner filed the clip.
	pub collection: Option<String>,
}

/// A saved clip visible to its owner.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Clip {
	/// Clip ID.
	pub id: Uuid,
	/// Captured material.
	pub content: ClipInput,
	/// Slug of the case that resulted, if the owner can still read it.
	pub case_slug: Option<String>,
	/// When the clip was saved.
	pub created_at: DateTime<Utc>,
}

/// Filter the clip inbox by collection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ClipCollection {
	/// Clips without a collection.
	Unfiled,
	/// Clips in the collection with the exact name.
	Named {
		/// Collection name.
		name: String,
	},
}

/// Changes to the fields the owner can edit.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ClipChanges {
	/// A note to set or remove. Omit to leave it alone.
	pub note: Option<TextChange>,
	/// A collection to set or remove. Omit to leave it alone.
	pub collection: Option<TextChange>,
}

/// An explicit edit to optional text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum TextChange {
	/// Replaces the field's value.
	Set {
		/// The replacement text.
		value: String,
	},
	/// Clears the field.
	Clear,
}

/// A counterexample or rescue someone saved for a physics claim.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SavedBreak {
	/// Saved break ID.
	pub id: Uuid,
	/// Case URL slug.
	pub case_slug: String,
	/// Claim ID within the case.
	pub claim_id: String,
	/// The full set of SI inputs used for the saved result.
	pub inputs: Inputs,
	/// Whether every input remained within the case's plausible range when saved.
	pub within_plausible: bool,
	/// The author's note, visible to readers of the case.
	pub note: Option<String>,
	/// When the result was saved.
	pub created_at: DateTime<Utc>,
}

/// What a person asks about a place.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct QuestionInput {
	/// The question as asked.
	pub text: String,
	/// The place the question concerns.
	pub place: Place,
	/// A public case the question concerns, when applicable.
	pub case_slug: Option<String>,
}

/// A publicly readable question about a place.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Question {
	/// Question ID.
	pub id: Uuid,
	/// Text, subject place and any related public case.
	pub content: QuestionInput,
	/// When the question was asked.
	pub created_at: DateTime<Utc>,
}

/// One result of a nearby question search.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NearbyQuestion {
	/// The question.
	pub question: Question,
	/// Geodesic distance from the search point, in metres.
	pub distance_m: f64,
	/// Number of answers to the question.
	pub answer_count: u64,
}

/// A question and one page of its answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct QuestionDetail {
	/// The question.
	pub question: Question,
	/// Answers, newest first.
	pub answers: Page<Answer>,
}

/// The evidence someone submits in answer to a question.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum AnswerContent {
	/// A physical measurement with a stated uncertainty.
	Measurement {
		/// The measured value in the stated unit.
		value: f64,
		/// The unit in which value and uncertainty are given.
		unit: String,
		/// Nonnegative uncertainty, in the stated unit.
		uncertainty: f64,
		/// How the measurement was made.
		method: String,
	},
	/// A link to documentary evidence.
	Document {
		/// The document's HTTP(S) address.
		url: String,
		/// How the document answers the question.
		note: String,
	},
}

/// A publicly readable answer to a question.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Answer {
	/// Answer ID.
	pub id: Uuid,
	/// The measurement or document offered.
	pub content: AnswerContent,
	/// Display name, present only with the author's permission.
	pub author_name: Option<String>,
	/// When the answer was recorded.
	pub created_at: DateTime<Utc>,
}

/// A run to save against a case's physics claim.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BreakInput {
	/// URL slug of the case.
	pub case_slug: String,
	/// Stable claim ID.
	pub claim_id: String,
	/// SI values overriding the case baseline.
	pub inputs: Inputs,
	/// An optional note for readers of the case.
	pub note: Option<String>,
}
