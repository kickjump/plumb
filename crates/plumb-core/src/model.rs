//! The Plumb contract: every type the CLI, the MCP server, the platform API and
//! the renderer exchange. JSON Schemas in `schemas/` are generated from these
//! types (`cargo run -p plumb-core --bin plumb-schemas`) and checked in CI, so
//! there is one source of truth.
//!
//! Conventions:
//! - Positions are `[lng, lat]` in WGS84 degrees.
//! - Instants are epoch milliseconds, UTC.
//! - Field names are `camelCase` in JSON.
//! - Accounts describe *roles* ("suspect", "the fire"), never named private people.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;

/// Version of this contract. Bumped on any breaking change to a schema.
pub const CONTRACT_VERSION: &str = "0.1.0";

/// A point on the ground: `[lng, lat]` in WGS84 degrees.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct LngLat(pub f64, pub f64);

impl LngLat {
	/// Longitude in degrees.
	pub fn lng(self) -> f64 {
		self.0
	}

	/// Latitude in degrees.
	pub fn lat(self) -> f64 {
		self.1
	}
}

/// A place with how sure we are of it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Place {
	/// Best estimate of the position.
	pub position: LngLat,
	/// One-sigma horizontal uncertainty, metres.
	#[serde(default)]
	pub uncertainty_m: f64,
}

/// An instant with how sure we are of it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct When {
	/// Best estimate, epoch milliseconds UTC.
	pub at: i64,
	/// Plus or minus, seconds.
	#[serde(default)]
	pub uncertainty_s: f64,
}

/// A closed time range, epoch milliseconds UTC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct TimeRange {
	/// Start, inclusive.
	pub start: i64,
	/// End, inclusive.
	pub end: i64,
}

/// `[west, south, east, north]` in degrees.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Bbox(pub f64, pub f64, pub f64, pub f64);

// Sources and evidence ------------------------------------------------------

/// What kind of thing a source is. Sensors are witnesses; media repeat claims.
#[derive(
	Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum SourceKind {
	/// A satellite, weather model or other instrument with no stake in the story.
	Sensor,
	/// A camera recording: CCTV, dashcam, phone.
	Camera,
	/// A person who says they saw or heard something.
	Witness,
	/// A government, police or agency statement.
	Official,
	/// A news organisation.
	Media,
	/// A social media post.
	Social,
	/// Output of a perception or language model.
	Model,
}

/// Who or what said or recorded something.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Source {
	/// Stable id within the case.
	pub id: String,
	/// Human-readable name, e.g. "NASA FEDS (VIIRS 375 m)".
	pub name: String,
	/// What kind of source this is.
	pub kind: SourceKind,
	/// Where to read or fetch it.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub url: Option<String>,
	/// Sources this one copies or derives from. Copies are not independent witnesses.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub derived_from: Vec<String>,
}

/// The format of an uploaded item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum EvidenceKind {
	/// A still image or screenshot.
	Image,
	/// A video clip.
	Video,
	/// An audio recording.
	Audio,
	/// A social media post, saved as text and optional screenshot.
	Post,
	/// A news article.
	Article,
	/// A document such as a statement or report.
	Document,
	/// A satellite scene or derived raster.
	Satellite,
}

/// A rung of the verification ladder, in the order they are climbed.
#[derive(
	Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum Rung {
	/// Hash, receipt time and duplicate lineage.
	Integrity,
	/// Embedded metadata: EXIF, C2PA, satellite headers.
	Metadata,
	/// Internal physics: shadows against the sun, scale, wakes.
	Physics,
	/// Agreement with independent sources: satellites, weather, other uploads.
	Corroboration,
	/// Seen before elsewhere (perceptual hash).
	Recycling,
	/// Synthetic-media detectors. Never decisive on its own.
	Synthetic,
}

/// How an item fared on one rung.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum RungStatus {
	/// The check ran and the item agrees.
	Pass,
	/// The check ran and the item disagrees.
	Fail,
	/// The check ran but could not decide.
	Inconclusive,
	/// The check has not run (yet).
	NotRun,
}

/// One rung's result for one evidence item.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RungResult {
	/// Which rung.
	pub rung: Rung,
	/// The outcome.
	pub status: RungStatus,
	/// One plain sentence on what was found.
	pub note: String,
}

/// What the uploader says about an item. Never trusted on its own.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Declared {
	/// When the uploader says it was captured.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub time: Option<When>,
	/// Where the uploader says it was captured.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub place: Option<Place>,
	/// Where it was found, for posts and articles.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub source_url: Option<String>,
	/// The uploader's description.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub description: Option<String>,
}

/// What Plumb read from the item itself.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Extracted {
	/// Capture time from embedded metadata.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub time: Option<When>,
	/// Capture position from embedded metadata. Never served publicly.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub place: Option<Place>,
	/// Camera or device model, when present.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub device: Option<String>,
}

/// An uploaded item, addressed by its content hash.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Evidence {
	/// Lowercase hex SHA-256 of the original bytes. The item's identity.
	pub sha256: String,
	/// What it is.
	pub kind: EvidenceKind,
	/// IANA media type, e.g. `image/jpeg`.
	pub media_type: String,
	/// Size of the original, bytes.
	pub bytes: u64,
	/// The case it was submitted to.
	pub case_id: String,
	/// When Plumb received it, epoch ms.
	pub received_at: i64,
	/// What the uploader says about it.
	#[serde(default)]
	pub declared: Declared,
	/// What Plumb read from it.
	#[serde(default)]
	pub extracted: Extracted,
	/// Verification ladder, one entry per rung that has been considered.
	#[serde(default)]
	pub provenance: Vec<RungResult>,
	/// Earlier item this is a copy of (same hash or near-duplicate).
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub duplicate_of: Option<String>,
}

// Claims, accounts and the world ---------------------------------------------

/// How someone got from the previous claimed position to this one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
	/// Walking or running.
	Foot,
	/// Cycling.
	Bicycle,
	/// Metro, tram or bus, door to door.
	Transit,
	/// Car or motorbike in urban traffic.
	Vehicle,
}

/// What a claim asserts, in a form the engine can test.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(
	tag = "type",
	rename_all = "kebab-case",
	rename_all_fields = "camelCase"
)]
pub enum Assertion {
	/// A subject was at a place at a time, having arrived by `arrival`.
	Presence {
		/// A role, e.g. "suspect".
		subject: String,
		/// Where.
		place: Place,
		/// When.
		time: When,
		/// How they got here from their previous presence.
		arrival: Mode,
	},
	/// A clip shows a flash and later hears its bang, from `camera`.
	FlashToBang {
		/// Where the camera was.
		camera: Place,
		/// Seconds between flash and bang.
		delay_s: f64,
		/// Plus or minus, seconds.
		delay_uncertainty_s: f64,
		/// The claimed source of the sound.
		site: LngLat,
	},
	/// Shadows in footage point along `bearing`, which dates the footage.
	ShadowBearing {
		/// Where the footage was filmed.
		place: LngLat,
		/// Bearing the shadows point along the ground, degrees from north.
		bearing_deg: f64,
		/// Plus or minus, degrees.
		tolerance_deg: f64,
		/// The time the footage is claimed to show.
		claimed_time: When,
	},
	/// An event (e.g. a fire) started here at this time.
	Start {
		/// A role, e.g. "the fire".
		subject: String,
		/// Where.
		place: Place,
		/// When.
		time: When,
	},
	/// An area (e.g. burned) had reached this size by this time.
	Area {
		/// A role, e.g. "the fire".
		subject: String,
		/// Claimed area, km².
		area_km2: f64,
		/// When.
		time: When,
	},
	/// The subject came within `distance_m` of a place by this time.
	Proximity {
		/// A role, e.g. "the fire".
		subject: String,
		/// The place it approached.
		place: Place,
		/// Claimed closest distance, metres.
		distance_m: f64,
		/// When.
		time: When,
	},
}

/// Something someone said happened.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Claim {
	/// Stable id within the case.
	pub id: String,
	/// The words as said or published.
	pub statement: String,
	/// Id of the [`Source`] that said it.
	pub source: String,
	/// The testable content.
	pub assertion: Assertion,
	/// Evidence hashes the claim rests on.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub evidence: Vec<String>,
}

/// One version of events: the claims it accepts plus its own hypotheses.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Account {
	/// Stable id within the case.
	pub id: String,
	/// The case this account is about.
	pub case_id: String,
	/// Short name, e.g. "The viral clip is genuine".
	pub title: String,
	/// Ids of case claims this account holds true.
	pub accepts: Vec<String>,
	/// Extra assertions this account adds, e.g. "took the metro".
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub hypotheses: Vec<Assertion>,
	/// What has to be true for this account, in plain words.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub assumptions: Vec<String>,
}

/// A crowd that slows movement through an area.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CrowdZone {
	/// Stable id.
	pub id: String,
	/// Outer ring, closed.
	pub polygon: Vec<LngLat>,
	/// Estimated head count.
	pub people: f64,
	/// Id of the [`Source`] for the estimate.
	pub source: String,
}

/// The physical world a case happens in: files the engine reads, relative to the case.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct World {
	/// Compact street graph (`{ bbox, nodes, edges }`) for routing.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub streets: Option<String>,
	/// Satellite incident record (FEDS steps, terrain, weather).
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub incident: Option<String>,
	/// Crowds present during the case.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub crowds: Vec<CrowdZone>,
	/// Air temperature for sound speed, °C.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub temperature_c: Option<f64>,
}

/// Everything known about one event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Case {
	/// Contract version this file follows.
	pub contract: String,
	/// Stable id, used in URLs and CLI arguments.
	pub id: String,
	/// Headline.
	pub title: String,
	/// Where, in words.
	pub place_name: String,
	/// Area the case covers.
	pub bbox: Bbox,
	/// Period the case covers.
	pub window: TimeRange,
	/// IANA time zone for showing local times.
	pub time_zone: String,
	/// Shown wherever the case is shown, e.g. "Fictional training scenario".
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub disclaimer: Option<String>,
	/// Physical inputs.
	pub world: World,
	/// Who said or recorded things.
	pub sources: Vec<Source>,
	/// Uploaded items.
	#[serde(default)]
	pub evidence: Vec<Evidence>,
	/// Things said to have happened.
	pub claims: Vec<Claim>,
	/// Versions of events to test against each other.
	#[serde(default)]
	pub accounts: Vec<Account>,
}

// Findings -------------------------------------------------------------------

/// How a claim or account fares against the evidence. Never "true".
#[derive(
	Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum Grade {
	/// Nothing contradicts it.
	Holds,
	/// It holds only at a stretch: near a physical limit or outside an expected margin.
	Strained,
	/// Physics or independent evidence rules it out.
	Breaks,
	/// Nothing observed can test it (a blind spot).
	Unverifiable,
}

impl Grade {
	/// Badness for ranking: `Breaks` is worst. `Unverifiable` sits between holds and strained.
	pub fn severity(self) -> u8 {
		match self {
			Grade::Holds => 0,
			Grade::Unverifiable => 1,
			Grade::Strained => 2,
			Grade::Breaks => 3,
		}
	}
}

/// What a check tested.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum CheckKind {
	/// Could the subject cover the ground in the time available?
	Movement,
	/// Do flash-to-bang delays place cameras at the right distance?
	Sound,
	/// Do the shadows fit the claimed time?
	Shadow,
	/// Does the claimed start fit the first satellite detection?
	SatelliteStart,
	/// Does the claimed area fit the satellite outlines either side?
	SatelliteArea,
	/// Does the claimed distance fit the satellite edge?
	SatelliteProximity,
}

/// A number with its unit, so findings are machine-readable.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Measurement {
	/// The value.
	pub value: f64,
	/// SI or plainly named unit: `m`, `s`, `m/s`, `deg`, `km2`.
	pub unit: String,
}

/// One deterministic test and its result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Check {
	/// Stable id within a verdict, e.g. `movement:beurs->bridge`.
	pub id: String,
	/// What was tested.
	pub kind: CheckKind,
	/// Claim ids involved.
	pub claims: Vec<String>,
	/// The result.
	pub grade: Grade,
	/// One plain sentence a person can read.
	pub finding: String,
	/// The numbers behind the finding.
	#[serde(default)]
	pub measurements: BTreeMap<String, Measurement>,
	/// What the check assumes, in plain words.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub assumptions: Vec<String>,
}

/// The result of testing one account.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Verdict {
	/// Contract version.
	pub contract: String,
	/// Engine version that produced this, for reproducibility.
	pub engine: String,
	/// The account tested.
	pub account_id: String,
	/// The case.
	pub case_id: String,
	/// Worst grade across the checks.
	pub grade: Grade,
	/// One-line summary.
	pub headline: String,
	/// Every check run.
	pub checks: Vec<Check>,
	/// Assumptions of the account and of the checks, deduplicated.
	pub assumptions: Vec<String>,
	/// Periods no observation covers.
	pub blind_spots: Vec<BlindSpot>,
}

/// A period nobody observed, so claims inside it cannot be tested.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct BlindSpot {
	/// The unobserved range.
	pub range: TimeRange,
	/// Plain description, e.g. "Between satellite passes".
	pub note: String,
}

/// Accounts ranked by how much evidence contradicts them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Comparison {
	/// The case.
	pub case_id: String,
	/// Best first.
	pub ranking: Vec<RankedAccount>,
}

/// One row of a [`Comparison`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RankedAccount {
	/// The account.
	pub account_id: String,
	/// Its title.
	pub title: String,
	/// Worst grade.
	pub grade: Grade,
	/// Count of checks per grade.
	pub counts: BTreeMap<Grade, u32>,
}

// Reenactments ---------------------------------------------------------------

/// The ground a reenactment is drawn on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(
	tag = "type",
	rename_all = "kebab-case",
	rename_all_fields = "camelCase"
)]
pub enum Stage {
	/// A street map with extruded buildings.
	Streets {
		/// Street graph file, relative to the case.
		streets: String,
	},
	/// 3D terrain from an incident record.
	Terrain {
		/// Incident file, relative to the case.
		incident: String,
	},
}

/// Where an actor is at a moment of scene time.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Keyframe {
	/// Scene time, epoch ms. Positions are interpolated along `path` between keyframes.
	pub at: i64,
	/// Position.
	pub position: LngLat,
	/// Grade of the movement that arrives here; absent on the first keyframe.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub grade: Option<Grade>,
}

/// Something that moves in the scene: a person, a vehicle, a fire front.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Actor {
	/// Stable id.
	pub id: String,
	/// A role label, never a private person's name.
	pub label: String,
	/// Where it is when.
	pub keyframes: Vec<Keyframe>,
	/// Ground path between keyframes (e.g. a street route), if not straight.
	#[serde(default, skip_serializing_if = "Vec::is_empty")]
	pub path: Vec<LngLat>,
	/// Grade of the movement, which colours the trail.
	pub grade: Grade,
}

/// A pin with a label at a place and time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Marker {
	/// Stable id.
	pub id: String,
	/// Label text.
	pub label: String,
	/// Where.
	pub position: LngLat,
	/// Shown from this scene time on.
	pub from: i64,
	/// Grade of the claim it marks, if any.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub grade: Option<Grade>,
}

/// A camera pose at a moment of video time.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CameraKey {
	/// Video time, seconds from the start.
	pub at_s: f64,
	/// What the camera looks at.
	pub target: LngLat,
	/// Distance from the target, metres.
	pub distance_m: f64,
	/// View direction, degrees clockwise from north.
	pub bearing_deg: f64,
	/// 0 looks straight down, 90 looks at the horizon.
	pub tilt_deg: f64,
}

/// On-screen text for a span of video time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Caption {
	/// Start, seconds.
	pub from_s: f64,
	/// End, seconds.
	pub to_s: f64,
	/// The text.
	pub text: String,
}

/// The closing card: what the engine concluded and on what assumptions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct VerdictCard {
	/// Video time the card appears, seconds. The event plays out before it.
	pub from_s: f64,
	/// Overall grade.
	pub grade: Grade,
	/// One-line conclusion.
	pub headline: String,
	/// The decisive findings.
	pub reasons: Vec<String>,
	/// What must be true for the conclusion to hold.
	pub assumptions: Vec<String>,
}

/// Everything a renderer needs to draw a reenactment. Built by the engine from a
/// verdict, so the video can only show what the simulation contains.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SceneSpec {
	/// Contract version.
	pub contract: String,
	/// The case.
	pub case_id: String,
	/// The account shown.
	pub account_id: String,
	/// Title card text.
	pub title: String,
	/// Disclaimer burned into every frame.
	pub watermark: String,
	/// Ground to draw on.
	pub stage: Stage,
	/// Scene time shown across the video.
	pub window: TimeRange,
	/// IANA time zone for the on-screen clock.
	pub time_zone: String,
	/// Video length, seconds.
	pub duration_s: f64,
	/// Frames per second.
	pub fps: u32,
	/// Output size, pixels `[width, height]`.
	pub size: (u32, u32),
	/// Moving things.
	pub actors: Vec<Actor>,
	/// Static pins (claims, cameras, sites).
	pub markers: Vec<Marker>,
	/// Camera path.
	pub camera: Vec<CameraKey>,
	/// Narration on screen.
	pub captions: Vec<Caption>,
	/// Closing verdict.
	pub verdict: VerdictCard,
}

/// Optional restyling of a finished render by a video model. The model may
/// change the look, never the content: no new actors, actions or objects.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Stylise {
	/// Provider id, e.g. `veo`, `runway`, `local`.
	pub provider: String,
	/// Style direction, e.g. "documentary, overcast, handheld".
	pub style: String,
}

/// A request to render a reenactment.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RenderJob {
	/// What to draw.
	pub scene: SceneSpec,
	/// Output file path (`.mp4`).
	pub output: String,
	/// Optional restyle after rendering.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub stylise: Option<Stylise>,
}

/// Watermark every reenactment carries.
pub const REENACTMENT_WATERMARK: &str = "Reenactment from a simulation, not footage";
