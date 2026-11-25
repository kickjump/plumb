//! Extended investigation sections for version 2 case documents.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::sync::Arc;

use chrono::DateTime;
use chrono::Utc;
use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;

use super::CaseDocument;
use super::CaseSource;
use super::Fit;
use super::Hypothesis;
use super::IdentifiedEvidence;
use super::Place;
use crate::validation::InvalidField;
use crate::validation::Result;

/// Shown beside ledger entries.
pub const LEDGER_EPISTEMIC_NOTE: &str = "Motive is not proof. Gains, losses, and actions under an explanation never establish or imply a verdict.";

/// Shown beside every set of precedents.
pub const PRECEDENT_SELECTION_NOTE: &str = "These examples were selected for context. They do not establish how often either account fails.";

/// Display with every explainer, outside its authored content.
pub const EXPLAINER_NOTICE: &str = "Written by an agent. This is not a Plumb finding.";

/// Shown when an explanation has no contrary rows in the case's matrix.
pub const NO_CONTRARY_EVIDENCE_NOTE: &str = "No contrary evidence is recorded in this matrix.";

/// Who authored or contributed to a case.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Author {
	/// A human author.
	Person {
		/// Display name or handle of the person.
		name: String,
	},
	/// An AI agent, which must identify the model that wrote the content.
	Agent {
		/// Name of the agent or tool.
		name: String,
		/// Identifier of the model that wrote the content.
		model: String,
	},
}

/// How the official account is represented in a who-benefits ledger.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum OfficialAccountRef {
	/// The official account is this hypothesis in `hypotheses` and carries a
	/// matching section in `ledger.by_hypothesis`.
	Included {
		/// ID of the hypothesis representing the official account.
		hypothesis_id: String,
		/// Citation identifying the issuing authority and what it said.
		source_id: String,
	},
	/// The official account is absent from the ledgered hypotheses, with the
	/// reason stated explicitly.
	Missing {
		/// Plain reason why the official account is missing from the ledger.
		reason: String,
	},
}

/// The specific institutional or public category of a ledger actor.
///
/// The format deliberately omits demographic categories (ethnic groups,
/// religions, nationalities as peoples) and unnamed collectives.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ActorEntity {
	/// A sovereign state or government entity.
	State,
	/// A named organisation, company, agency, or institution.
	Organisation,
	/// A public or institutional office, optionally naming its holder at the time.
	Office {
		/// State, agency, or institution that the office belongs to.
		institution: String,
		/// Named holder of the office at the time, when relevant.
		#[serde(default, skip_serializing_if = "Option::is_none")]
		holder: Option<String>,
	},
	/// A named person acting in a documented public role.
	PublicPerson {
		/// Public role or capacity in which the person acted.
		public_role: String,
		/// Organisation or institution for that role, when applicable.
		#[serde(default, skip_serializing_if = "Option::is_none")]
		affiliation: Option<String>,
	},
}

/// A specific, sourced actor named in a who-benefits ledger.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Actor {
	/// Identifier unique among this ledger's actors.
	pub id: String,
	/// Specific name of the state, organisation, office, or individual.
	pub name: String,
	/// Specific entity classification (`state`, `organisation`, `office`, or `public_person`).
	pub entity: ActorEntity,
	/// Citation establishing this actor's identity and role.
	pub source_id: String,
}

/// Whether a ledger entry records a gain, a loss, or a documented action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LedgerEntryKind {
	/// A documented gain or benefit to the actor.
	Gain,
	/// A documented loss, cost, or harm to the actor.
	Loss,
	/// A documented action taken by the actor.
	Action,
}

/// One sourced record of what a specific actor gained, lost, or did under an explanation.
///
/// Intentionally carries no verdict, score, weight, or probability: motive is not proof.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LedgerEntry {
	/// Referenced actor, by ID from `ledger.actors`.
	pub actor_id: String,
	/// Whether this entry records a gain, a loss, or an action.
	pub kind: LedgerEntryKind,
	/// Plain statement of the documented gain, loss, or action.
	pub summary: String,
	/// Citation supporting this specific gain, loss, or action.
	pub source_id: String,
}

/// One explanation's section in the who-benefits ledger.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum HypothesisLedger {
	/// Documented gains, losses, and actions evaluated under this explanation.
	Documented {
		/// Non-empty list of sourced ledger entries.
		entries: Vec<LedgerEntry>,
	},
	/// Explicitly marked as missing or not yet compiled for this explanation.
	Missing {
		/// Plain reason why this explanation's ledger is absent.
		reason: String,
	},
}

/// Who gained, lost, and acted under every hypothesis in the case.
///
/// Display [`LEDGER_EPISTEMIC_NOTE`] beside this ledger.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BenefitsLedger {
	/// Which hypothesis represents the official account, or why it is missing.
	pub official_account: OfficialAccountRef,
	/// Specific, sourced actors referenced by entries in this ledger.
	pub actors: Vec<Actor>,
	/// Exactly one ledger section per hypothesis in `CaseDocument.hypotheses`, keyed by hypothesis ID.
	pub by_hypothesis: BTreeMap<String, HypothesisLedger>,
}

/// Which account failed when later evidence emerged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PrecedentOutcome {
	/// The official account at the time did not hold up.
	OfficialAccountFell,
	/// The competing or alternative theory did not hold up.
	AlternativeTheoryFell,
	/// Later evidence contradicted parts of both or left the matter unsettled.
	MixedOrUnresolved,
}

/// How long it took for later evidence to clarify what happened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ResolutionSpan {
	/// Lower bound in whole days (`0` if resolved the same day).
	pub min_days: u32,
	/// Upper bound in whole days (equal to `min_days` when known precisely).
	pub max_days: u32,
}

/// One documented historical precedent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Precedent {
	/// Identifier unique among this case's precedents.
	pub id: String,
	/// Short display title of the historical event.
	pub title: String,
	/// What was claimed at the time.
	pub claimed_at_the_time: String,
	/// What later turned out.
	pub what_turned_out: String,
	/// How long it took for that to emerge, when resolved and known.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub time_to_resolution: Option<ResolutionSpan>,
	/// Whether the official account fell, the alternative theory fell, or the outcome was mixed.
	pub outcome: PrecedentOutcome,
	/// Supporting sources, by source ID (at least one).
	pub source_ids: Vec<String>,
}

/// Illustrative historical precedents collected for a case.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PrecedentSet {
	/// Why one outcome direction is absent, when the set only has one.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub missing_direction_reason: Option<String>,
	/// Documented precedents (at least one).
	pub items: Vec<Precedent>,
}

/// Counts within the selected precedents, for display beside the selection notice.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct PrecedentDirectionCounts {
	/// Examples where the official account fell.
	pub official_account_fell: usize,
	/// Examples where the alternative theory fell.
	pub alternative_theory_fell: usize,
}

impl PrecedentSet {
	/// Counts precedents in each direction. Mixed or unresolved outcomes are separate.
	pub fn direction_counts(&self) -> PrecedentDirectionCounts {
		let mut counts = PrecedentDirectionCounts::default();
		for precedent in &self.items {
			match precedent.outcome {
				PrecedentOutcome::OfficialAccountFell => counts.official_account_fell += 1,
				PrecedentOutcome::AlternativeTheoryFell => counts.alternative_theory_fell += 1,
				PrecedentOutcome::MixedOrUnresolved => {}
			}
		}
		counts
	}
}

/// A position on or above Earth's WGS 84 ellipsoid.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GlobePosition {
	/// Latitude from −90 (south pole) to 90 (north pole).
	pub lat_deg: f64,
	/// Longitude from −180 to 180, positive east.
	pub lon_deg: f64,
	/// Altitude above the surface in metres (−500 to 100,000,000).
	pub altitude_m: f64,
}

/// Camera pose on the 3D globe for one walkthrough step.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WalkthroughCamera {
	/// Place beneath the camera.
	pub place: Place,
	/// Camera altitude above the surface, in metres (20 to 100,000,000).
	pub height_m: f64,
	/// Clockwise heading from north, in degrees (0 to 360).
	pub heading_deg: f64,
	/// Tilt angle from nadir, in degrees (0 looks straight down; max 89.9).
	pub tilt_deg: f64,
}

/// A pure-data trajectory polyline shown on the globe during a walkthrough step.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WalkthroughPath {
	/// Plain-text label for the path.
	pub label: String,
	/// Ordered positions along the path (2 to 128 points).
	pub points: Vec<GlobePosition>,
	/// Whether the path is drawn dashed (for example, an estimated or unpublished track).
	#[serde(default)]
	pub dashed: bool,
}

/// A pure-data point mark or geodesic ring shown on the globe during a walkthrough step.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WalkthroughMark {
	/// Plain-text label for the mark.
	pub label: String,
	/// Position on or above Earth.
	pub position: GlobePosition,
	/// Optional geodesic circle radius in metres (1 to 20,000,000).
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub radius_m: Option<f64>,
}

/// One spoken sentence and its citations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NarratedSentence {
	/// Plain text to be spoken aloud (no markup, no script, no remote resource).
	pub text: String,
	/// Claims in this case cited for this sentence, by claim ID.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub claim_ids: Vec<String>,
	/// Sources in this case cited for this sentence, by source ID.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub source_ids: Vec<String>,
}

/// One camera-directed stop in a narrated walkthrough.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WalkthroughStep {
	/// Identifier unique among this walkthrough's steps.
	pub id: String,
	/// Camera position, height, heading, and tilt.
	pub camera: WalkthroughCamera,
	/// UTC moment displayed on the globe.
	pub moment: DateTime<Utc>,
	/// Claims visible during this step, by claim ID.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub visible_claim_ids: Vec<String>,
	/// Paths visible on the globe during this step.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub paths: Vec<WalkthroughPath>,
	/// Point marks or geodesic circles visible on the globe during this step.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub marks: Vec<WalkthroughMark>,
	/// Short plain-text on-screen caption.
	pub caption: String,
	/// Spoken sentences, each with its own claim or source citations.
	pub narration: Vec<NarratedSentence>,
	/// Duration of this step in milliseconds (1,000 to 60,000).
	pub duration_ms: u32,
	/// Explanations presented in this step, by hypothesis ID.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub hypothesis_ids: Vec<String>,
}

/// A narrated, camera-directed walkthrough stored purely as data.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Walkthrough {
	/// Plain-text display title of the walkthrough.
	pub title: String,
	/// Ordered steps (1 to 32).
	pub(super) steps: Vec<WalkthroughStep>,
}

/// The walkthrough available to a player or exporter.
#[derive(Debug)]
pub struct WalkthroughPlayback<'a> {
	/// The title of the walkthrough.
	pub title: &'a str,
	/// The sequence to play, including any generated closing balance.
	pub steps: Vec<PlaybackStep<'a>>,
}

/// A stop in the playback sequence.
#[derive(Debug)]
pub enum PlaybackStep<'a> {
	/// Play the author's stop and show the contrary evidence together.
	Authored {
		/// Camera, plain text, and narration.
		step: &'a WalkthroughStep,
		/// Generated from the case's evidence matrix.
		balance: Vec<HypothesisBalance<'a>>,
	},
	/// Show balance for explanations absent from the author's stops.
	ClosingBalance(Vec<HypothesisBalance<'a>>),
}

impl<'a> PlaybackStep<'a> {
	/// The generated evidence to show at this stop.
	pub fn balance(&self) -> &[HypothesisBalance<'a>] {
		match self {
			Self::Authored { balance, .. } | Self::ClosingBalance(balance) => balance,
		}
	}
}

/// Evidence that the current matrix marks as contrary to one explanation.
#[derive(Debug, Clone)]
pub struct HypothesisBalance<'a> {
	/// The canonical explanation from the case.
	pub hypothesis: &'a Hypothesis,
	/// Canonical contrary rows, or an explicit statement that none are recorded.
	pub contrary: ContraryEvidence<'a>,
}

/// What to show beside the presented explanation.
#[derive(Debug, Clone)]
pub enum ContraryEvidence<'a> {
	/// The current matrix marks no evidence as contrary.
	NoneRecorded,
	/// Display these contrary rows and their own citations.
	Rows(Arc<[PlaybackEvidence<'a>]>),
}

/// A canonical observation and its resolved citations.
#[derive(Debug)]
pub struct PlaybackEvidence<'a> {
	/// The row's stable identifier.
	pub id: &'a str,
	/// Text and judgements as recorded in the matrix.
	pub row: &'a IdentifiedEvidence,
	/// The row's sources, including any excerpts.
	pub sources: Vec<&'a CaseSource>,
}

impl CaseDocument {
	/// Resolves a citation, including its excerpt, for display and editorial review.
	pub fn source(&self, id: &str) -> Option<&CaseSource> {
		self.sources.iter().find(|source| source.id == id)
	}

	/// Returns the only playback sequence for the case's walkthrough.
	///
	/// # Errors
	///
	/// Returns an error if a referenced hypothesis, evidence ID, or source is missing.
	pub fn walkthrough_playback(&self) -> Result<Option<WalkthroughPlayback<'_>>> {
		let Some(walkthrough) = &self.walkthrough else {
			return Ok(None);
		};
		let matrix_balance = self
			.hypotheses
			.iter()
			.map(|hypothesis| Ok((hypothesis.id.as_str(), self.hypothesis_balance(hypothesis)?)))
			.collect::<Result<BTreeMap<_, _>>>()?;
		let mut steps = walkthrough
			.steps
			.iter()
			.map(|step| {
				let balance = step
					.hypothesis_ids
					.iter()
					.map(|id| {
						matrix_balance.get(id.as_str()).cloned().ok_or_else(|| {
							InvalidField::new("walkthrough", format!("unknown hypothesis: {id}"))
						})
					})
					.collect::<Result<_>>()?;
				Ok(PlaybackStep::Authored { step, balance })
			})
			.collect::<Result<Vec<_>>>()?;
		let presented: BTreeSet<_> = walkthrough
			.steps
			.iter()
			.flat_map(|step| &step.hypothesis_ids)
			.collect();
		let remaining_balance = self
			.hypotheses
			.iter()
			.filter(|hypothesis| !presented.contains(&hypothesis.id))
			.map(|hypothesis| matrix_balance[hypothesis.id.as_str()].clone())
			.collect::<Vec<_>>();
		if !remaining_balance.is_empty() {
			steps.push(PlaybackStep::ClosingBalance(remaining_balance));
		}
		Ok(Some(WalkthroughPlayback {
			title: &walkthrough.title,
			steps,
		}))
	}

	fn hypothesis_balance<'a>(
		&'a self,
		hypothesis: &'a Hypothesis,
	) -> Result<HypothesisBalance<'a>> {
		let rows: Vec<_> = self
			.evidence
			.rows()
			.filter(|row| row.observation.fits.get(&hypothesis.id) == Some(&Fit::DoesNotFit))
			.map(|row| {
				let id = row.id.as_deref().ok_or_else(|| {
					InvalidField::new("evidence", "walkthrough balance needs a stable evidence ID")
				})?;
				let sources = row
					.observation
					.source_ids
					.iter()
					.map(|id| {
						self.source(id).ok_or_else(|| {
							InvalidField::new("evidence", format!("unknown source: {id}"))
						})
					})
					.collect::<Result<_>>()?;
				Ok(PlaybackEvidence { id, row, sources })
			})
			.collect::<Result<_>>()?;
		let contrary = if rows.is_empty() {
			ContraryEvidence::NoneRecorded
		} else {
			ContraryEvidence::Rows(rows.into())
		};
		Ok(HypothesisBalance {
			hypothesis,
			contrary,
		})
	}
}

/// An interactive explainer stored as `leptoskit_agent_ui` Markdown-with-components
/// markup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Explainer {
	/// Identifier unique among this case's explainers.
	pub id: String,
	/// Display title of the explainer.
	pub title: String,
	/// One-line plain-text summary of what the explainer illustrates.
	pub summary: String,
	/// Claims in this case addressed by this explainer, by claim ID (at least one).
	pub claim_ids: Vec<String>,
	/// Sources in this case cited by this explainer, by source ID (at least one).
	pub source_ids: Vec<String>,
	/// `leptoskit_agent_ui` Markdown-with-components document.
	pub body: String,
}
