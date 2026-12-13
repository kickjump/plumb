//! Compare a measured interval with competing assumptions on a spherical Earth.
//! Evidence groups are counted separately and never change the physical result.

mod evaluate;
mod examples;
mod validate;

pub use evaluate::evaluate;
pub use examples::examples;
use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;

/// An editable question with one observation shared by all scenarios.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Investigation {
	pub title: String,
	pub question: String,
	pub origin: Place,
	pub destination: Place,
	pub kind: Kind,
	/// Positive elapsed seconds for travel or sound, nonnegative observer height in metres for sightlines.
	pub observed: f64,
	/// Symmetric uncertainty in the same units as the observation.
	pub tolerance: f64,
	/// One to six alternatives in display order.
	#[schemars(length(min = 1, max = 6))]
	pub scenarios: Vec<Scenario>,
	/// Up to 32 citations or field notes.
	#[schemars(length(max = 32))]
	pub evidence: Vec<Evidence>,
}

/// A point in decimal degrees, positive north and east.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Place {
	pub name: String,
	#[schemars(range(min = -90, max = 90))]
	pub lat: f64,
	#[schemars(range(min = -180, max = 180))]
	pub lon: f64,
}

/// Selects the physical model and units for this question.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
	/// Great-circle travel at an average ground speed in km/h.
	Journey,
	/// Delay at an effective sound speed in m/s.
	Sound,
	/// Visibility of a target whose top is a given height in metres above the sphere.
	Horizon,
}

/// Inclusive range of average ground speed (journey, km/h), effective wave
/// speed (sound, m/s) or target height (horizon, m). Speeds must be positive.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Scenario {
	pub name: String,
	pub low: f64,
	pub high: f64,
	pub assumption: String,
}

/// A citation or field note. Sources derived from the same record share a group.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Evidence {
	pub source: String,
	/// A public HTTPS link or the empty string for offline material.
	pub url: String,
	pub note: String,
	/// Reuse for the same underlying record. Case and whitespace differences are ignored.
	pub group: String,
	/// Exactly one entry per scenario in the same order.
	pub stances: Vec<Stance>,
}

/// The author's assessment of a source for one scenario.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Stance {
	Supports,
	Challenges,
	Neutral,
}

/// A physical comparison and its limitations.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Report {
	pub distance_km: f64,
	/// One finding per scenario in the order supplied.
	pub findings: Vec<Finding>,
	pub caveat: String,
}

/// Predicted elapsed seconds or combined horizon reach in kilometres.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Finding {
	pub verdict: Verdict,
	pub predicted_low: f64,
	pub predicted_high: f64,
	/// Required speed or minimum target height at the central observation, in scenario units.
	pub threshold: f64,
	/// Groups with support and no challenges.
	pub supports: u32,
	/// Groups with challenges and no support.
	pub challenges: u32,
	/// Groups with both support and challenges.
	pub mixed: u32,
	pub explanation: String,
	pub next_test: String,
}

/// Whether the scenario can account for all, some or none of the observed range.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
	Fits,
	Borderline,
	Conflicts,
}
