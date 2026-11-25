//! Extended investigation sections for version 2 case documents.
//!
//! Every section here is optional on [`super::CaseDocument`], keeping version 1
//! documents valid unchanged while enforcing Plumb's epistemic and safety rules
//! by construction.

use std::collections::BTreeMap;

use chrono::DateTime;
use chrono::Utc;
use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;

use super::Place;

/// Mandatory notice carried by every who-benefits ledger so readers see it in the document.
pub const LEDGER_EPISTEMIC_NOTE: &str = "Motive is not proof. Gains, losses, and actions under an explanation never establish or imply a verdict.";

/// Mandatory notice carried by any corpus containing news queries or pinned publications.
pub const CORPUS_PUBLICATION_NOTE: &str = "Publication evidence only: a news item is evidence that something was published, not that it happened.";

// ---------------------------------------------------------------------------
// Rule 9: Who made this
// ---------------------------------------------------------------------------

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

/// Record of a human review of the case.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HumanReview {
	/// Name or handle of the person who reviewed the case.
	pub reviewer: String,
	/// UTC timestamp when the person completed the review.
	pub reviewed_at: DateTime<Utc>,
	/// Optional note on what the reviewer checked.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub note: Option<String>,
}

/// Editorial publication status of a case.
///
/// Anything drafted with an agent remains a draft until a person reviews and
/// publishes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum PublicationStatus {
	/// Unpublished draft; required for any agent-drafted case until a person publishes it.
	Draft,
	/// Published by a named person.
	Published {
		/// Name or handle of the person who published the case.
		published_by: String,
		/// UTC timestamp when the person published the case.
		published_at: DateTime<Utc>,
	},
}

/// Authorship, human review status, and draft/published state of a case.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CaseAuthorship {
	/// People and/or agents who authored the case (at least one).
	pub authors: Vec<Author>,
	/// Record of human review, when a person has reviewed the case.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub review: Option<HumanReview>,
	/// Whether the case is still a draft or has been published by a person.
	pub publication: PublicationStatus,
}

// ---------------------------------------------------------------------------
// Rules 1, 2, 3: Who-benefits ledger
// ---------------------------------------------------------------------------

/// How the official account is represented in a who-benefits ledger.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum OfficialAccountRef {
	/// The official account is this hypothesis in `hypotheses` and carries a
	/// matching section in `ledger.by_hypothesis`.
	Included {
		/// ID of the hypothesis representing the official account.
		hypothesis_id: String,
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
	/// Sources establishing this actor's identity and role, by source ID.
	pub source_ids: Vec<String>,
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
	/// Supporting sources, by source ID (at least one).
	pub source_ids: Vec<String>,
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
/// Motive is not proof: every ledger carries [`LEDGER_EPISTEMIC_NOTE`] verbatim
/// and covers every hypothesis symmetrically (including the official account,
/// or explicitly recording that it is missing).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BenefitsLedger {
	/// Mandatory notice visible to readers; must match [`LEDGER_EPISTEMIC_NOTE`].
	pub epistemic_note: String,
	/// Which hypothesis represents the official account, or why it is missing.
	pub official_account: OfficialAccountRef,
	/// Specific, sourced actors referenced by entries in this ledger.
	pub actors: Vec<Actor>,
	/// Exactly one ledger section per hypothesis in `CaseDocument.hypotheses`, keyed by hypothesis ID.
	pub by_hypothesis: BTreeMap<String, HypothesisLedger>,
}

// ---------------------------------------------------------------------------
// Rule 4: Both directions of history (Precedents)
// ---------------------------------------------------------------------------

/// How the precedents in a case were selected.
///
/// Only an exhaustive selection with a stated inclusion rule may carry a rate note.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum PrecedentSelection {
	/// Hand-picked examples chosen for context; cannot present a statistical rate.
	Illustrative {
		/// Plain explanation of how these examples were picked and why they are not a rate.
		criterion: String,
	},
	/// Defined by a reproducible, exhaustive rule over a stated population and time window.
	Exhaustive {
		/// Reproducible inclusion rule stating population, time span, and criteria.
		inclusion_rule: String,
		/// Optional rate statement scoped strictly to the stated inclusion rule.
		#[serde(default, skip_serializing_if = "Option::is_none")]
		rate_note: Option<String>,
	},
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
	/// Plain-language description of the timeline (for example, `"14 days until the log check"`).
	pub note: String,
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
	/// How long it took for that to emerge.
	pub time_to_resolution: ResolutionSpan,
	/// Whether the official account fell, the alternative theory fell, or the outcome was mixed.
	pub outcome: PrecedentOutcome,
	/// Supporting sources, by source ID (at least one).
	pub source_ids: Vec<String>,
}

/// Historical precedents collected for a case, with their selection rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PrecedentSet {
	/// How this set was chosen, and whether an exhaustive inclusion rule permits a rate.
	pub selection: PrecedentSelection,
	/// Documented precedents (at least one).
	pub items: Vec<Precedent>,
}

// ---------------------------------------------------------------------------
// Rule 5: Corpus of what else was happening
// ---------------------------------------------------------------------------

/// Inclusive UTC time window `[start, end]` queried in the atlas store.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TimeRange {
	/// Inclusive start of the window (UTC).
	pub start: DateTime<Utc>,
	/// Inclusive end of the window (UTC).
	pub end: DateTime<Utc>,
}

/// Geographic centre and search radius in kilometres for a corpus query.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SearchArea {
	/// Centre point and display label.
	pub place: Place,
	/// Geodesic radius in kilometres (`> 0` and `<= 20,050`).
	pub radius_km: f64,
}

/// World-event category matching `plumb_atlas::events::EventKind`.
#[derive(
	Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum CorpusEventKind {
	/// Seismic event.
	Earthquake,
	/// Cyclone, hurricane, typhoon, or severe storm.
	Storm,
	/// Wildfire or large vegetation fire.
	Wildfire,
	/// Volcanic eruption or unrest.
	VolcanicActivity,
	/// Orbital or suborbital rocket or spacecraft launch.
	Launch,
	/// Military clash, strike, or armed attack.
	ArmedConflict,
	/// Public demonstration, rally, strike, or civil unrest.
	Protest,
	/// Election, treaty, legislative action, coup, or diplomatic milestone.
	PoliticalEvent,
	/// Natural or industrial disaster.
	Disaster,
	/// Event outside the categories above.
	Other,
}

/// A bounded question put to Plumb's atlas event or news store.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum CorpusQuery {
	/// World-events query matching `atlas::events_nearby` and `atlas::event_counts_by_day`.
	Events {
		/// Identifier unique among this corpus's queries.
		id: String,
		/// Inclusive UTC window queried.
		time: TimeRange,
		/// Optional geographic centre and radius in kilometres.
		#[serde(default, skip_serializing_if = "Option::is_none")]
		area: Option<SearchArea>,
		/// Optional filter of event kinds (empty means all kinds).
		#[serde(default, skip_serializing_if = "Vec::is_empty")]
		event_kinds: Vec<CorpusEventKind>,
		/// Optional atlas source slug filter (for example `usgs-earthquakes`).
		#[serde(default, skip_serializing_if = "Option::is_none")]
		source_slug: Option<String>,
		/// Optional note explaining why this window was queried.
		#[serde(default, skip_serializing_if = "Option::is_none")]
		note: Option<String>,
	},
	/// News-coverage query matching `atlas::stored_news_for_query` and `atlas::news_summary`.
	News {
		/// Identifier unique among this corpus's queries.
		id: String,
		/// Subject query string (1 to 120 characters, no control characters).
		subject: String,
		/// Inclusive UTC window queried.
		time: TimeRange,
		/// Optional geographic focus (place and radius in kilometres).
		#[serde(default, skip_serializing_if = "Option::is_none")]
		area: Option<SearchArea>,
		/// Optional note explaining why this subject window was queried.
		#[serde(default, skip_serializing_if = "Option::is_none")]
		note: Option<String>,
	},
}

/// One world event pinned from Plumb's atlas store by source and ID.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PinnedEvent {
	/// Atlas source slug (for example `usgs-earthquakes`).
	pub source_slug: String,
	/// Upstream event identifier within that atlas source.
	pub source_event_id: String,
	/// Optional HTTP(S) reference link for the catalogue record.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub url: Option<String>,
	/// Optional ID of the `events` query in `corpus.queries` that surfaced this record.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub query_id: Option<String>,
	/// Short note on why this event was pinned to the case.
	pub note: String,
}

/// One published news item pinned from Plumb's atlas store by link and ID.
///
/// Evidence that something was published, not that it happened. Never stores
/// copies of article text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PinnedPublication {
	/// Atlas source slug (for example `gdelt-doc-2`).
	pub source_slug: String,
	/// Stable item identifier in the atlas store (such as `atlas_news_items.item_key`).
	pub atlas_item_id: String,
	/// Published article HTTP(S) URL.
	pub url: String,
	/// Publisher or outlet name.
	pub publisher: String,
	/// Published headline (bounded; never full article text).
	pub headline: String,
	/// Publication or first-seen timestamp in UTC, when known.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub published_at: Option<DateTime<Utc>>,
	/// Optional ID of the `news` query in `corpus.queries` that surfaced this item.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub query_id: Option<String>,
	/// Short note explaining why this publication is relevant as publication evidence.
	pub note: String,
}

/// Questions put to Plumb's atlas store around the case, plus pinned events and
/// pinned publications kept strictly separate.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ContextCorpus {
	/// Epistemic notice keeping publication evidence separate from evidence of occurrence.
	/// Required to match [`CORPUS_PUBLICATION_NOTE`] whenever any news query or pinned
	/// publication is present.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub publication_note: Option<String>,
	/// Bounded atlas queries asked for this case (at least one).
	pub queries: Vec<CorpusQuery>,
	/// World events pinned by atlas source and ID (catalogue records of occurrences).
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub pinned_events: Vec<PinnedEvent>,
	/// News items pinned by link and atlas ID (publication evidence only, never article copies).
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub pinned_publications: Vec<PinnedPublication>,
}

// ---------------------------------------------------------------------------
// Rules 6 & 7: Narrated walkthrough (pure data, never one-sided)
// ---------------------------------------------------------------------------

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

/// One spoken narration line and the case claims or sources that support it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NarrationLine {
	/// Plain text to be spoken aloud (no markup, no script, no remote resource).
	pub text: String,
	/// Claims in this case backing this line, by claim ID.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub claim_ids: Vec<String>,
	/// Sources in this case backing this line, by source ID.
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
	/// Spoken narration line and its supporting claims or sources.
	pub narration: NarrationLine,
	/// Duration of this step in milliseconds (1,000 to 60,000).
	pub duration_ms: u32,
	/// Explanations presented in this step, by hypothesis ID.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub hypothesis_ids: Vec<String>,
	/// Rows of `CaseDocument.evidence` covered by this step, by 0-based index.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub evidence_indices: Vec<usize>,
}

/// A narrated, camera-directed walkthrough stored purely as data.
///
/// Contains no scripting, markup, or remote resources, and cannot present a
/// hypothesis while omitting contrary (`does_not_fit`) evidence from the case.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Walkthrough {
	/// Plain-text display title of the walkthrough.
	pub title: String,
	/// Ordered steps (1 to 32).
	pub steps: Vec<WalkthroughStep>,
}

// ---------------------------------------------------------------------------
// Rule 8: Agent-written explainer (leptoskit_agent_ui markup as data)
// ---------------------------------------------------------------------------

/// An interactive explainer stored as `leptoskit_agent_ui` Markdown-with-components
/// markup.
///
/// Data, never code: validated against the built-in `leptoskit_agent_ui`
/// component registry, class restrictions, formula grammar, size limits, and
/// web-URL limits.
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
