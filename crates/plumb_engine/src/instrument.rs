//! The catalogue of instruments and the two functions that matter: [`describe`] and [`evaluate`].

use core::fmt;
use core::str::FromStr;

use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;

use crate::error::EngineError;
use crate::error::Result;
use crate::finding::Finding;
use crate::input::InputSpec;
use crate::input::Inputs;
use crate::input::Resolved;
use crate::input::Source;
use crate::instruments::blast_effects;
use crate::instruments::booster_return;
use crate::instruments::fall_ballistic;
use crate::instruments::flow_capacity;
use crate::instruments::launch_ascent;
use crate::instruments::launch_delta_v;
use crate::instruments::motion_travel;
use crate::instruments::orbit_state;
use crate::instruments::reentry_heating;
use crate::instruments::route_time;
use crate::instruments::sight_horizon;
use crate::instruments::sight_obstruction;
use crate::instruments::sound_arrival;
use crate::instruments::sun_shadow;
use crate::instruments::timeline_order;

/// The id of one instrument.
#[derive(
	Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
pub enum InstrumentId {
	/// What trajectory is this altitude, speed and direction?
	#[serde(rename = "orbit.state")]
	OrbitState,
	/// Can this vehicle's fuel supply give the velocity change an orbit needs?
	#[serde(rename = "launch.delta_v")]
	LaunchDeltaV,
	/// A step-by-step flight to orbit.
	#[serde(rename = "launch.ascent")]
	LaunchAscent,
	/// Can a booster fly back and be caught?
	#[serde(rename = "booster.return")]
	BoosterReturn,
	/// How far away could something be seen?
	#[serde(rename = "sight.horizon")]
	SightHorizon,
	/// When does a sound arrive?
	#[serde(rename = "sound.arrival")]
	SoundArrival,
	/// Where is the sun, and what shadow does it make?
	#[serde(rename = "sun.shadow")]
	SunShadow,
	/// How fast must someone move to get from A to B in time?
	#[serde(rename = "motion.travel")]
	MotionTravel,
	/// Could a body survive coming back from space?
	#[serde(rename = "reentry.heating")]
	ReentryHeating,
	/// How long would something take to fall, and how far could it land?
	#[serde(rename = "fall.ballistic")]
	FallBallistic,
	/// What does an explosion do at a distance?
	#[serde(rename = "blast.effects")]
	BlastEffects,
	/// Could a route of this length be covered in this time?
	#[serde(rename = "route.time")]
	RouteTime,
	/// How many vehicles or people can pass a road or an exit in this time?
	#[serde(rename = "flow.capacity")]
	FlowCapacity,
	/// Is the line between an observer and a target blocked by something in between?
	#[serde(rename = "sight.obstruction")]
	SightObstruction,
	/// Can two reported times, for events that must happen in order, both be right?
	#[serde(rename = "timeline.order")]
	TimelineOrder,
}

impl InstrumentId {
	/// Every instrument, in catalogue order.
	pub const ALL: [Self; 15] = [
		Self::OrbitState,
		Self::LaunchDeltaV,
		Self::LaunchAscent,
		Self::BoosterReturn,
		Self::SightHorizon,
		Self::SoundArrival,
		Self::SunShadow,
		Self::MotionTravel,
		Self::ReentryHeating,
		Self::FallBallistic,
		Self::BlastEffects,
		Self::RouteTime,
		Self::FlowCapacity,
		Self::SightObstruction,
		Self::TimelineOrder,
	];

	/// The dotted id, for example `launch.delta_v`.
	pub const fn as_str(self) -> &'static str {
		match self {
			Self::OrbitState => "orbit.state",
			Self::LaunchDeltaV => "launch.delta_v",
			Self::LaunchAscent => "launch.ascent",
			Self::BoosterReturn => "booster.return",
			Self::SightHorizon => "sight.horizon",
			Self::SoundArrival => "sound.arrival",
			Self::SunShadow => "sun.shadow",
			Self::MotionTravel => "motion.travel",
			Self::ReentryHeating => "reentry.heating",
			Self::FallBallistic => "fall.ballistic",
			Self::BlastEffects => "blast.effects",
			Self::RouteTime => "route.time",
			Self::FlowCapacity => "flow.capacity",
			Self::SightObstruction => "sight.obstruction",
			Self::TimelineOrder => "timeline.order",
		}
	}
}

impl fmt::Display for InstrumentId {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.write_str(self.as_str())
	}
}

impl FromStr for InstrumentId {
	type Err = EngineError;

	fn from_str(s: &str) -> Result<Self> {
		Self::ALL
			.into_iter()
			.find(|i| i.as_str() == s)
			.ok_or_else(|| EngineError::UnknownInstrument { id: s.to_owned() })
	}
}

/// Everything a person or a language model needs to choose and fill in an instrument.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct InstrumentSpec {
	/// The id, for example `orbit.state`.
	pub id: InstrumentId,
	/// A short title.
	pub title: String,
	/// The question it answers, in plain words.
	pub question: String,
	/// The claim its verdict is about.
	pub claim: String,
	/// Its inputs, with ranges and sources.
	pub inputs: Vec<InputSpec>,
	/// What the model leaves out. Shown next to every finding.
	pub limits: Vec<String>,
	/// The formulas it uses, with where they come from.
	pub formulas: Vec<Formula>,
}

/// A formula and its citation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Formula {
	/// The formula in plain text.
	pub expression: String,
	/// What it gives.
	pub meaning: String,
	/// Where it comes from.
	pub source: Source,
}

impl Formula {
	pub(crate) fn new(expression: &str, meaning: &str, source: Source) -> Self {
		Self {
			expression: expression.to_owned(),
			meaning: meaning.to_owned(),
			source,
		}
	}
}

/// The specification of one instrument.
pub fn describe(id: InstrumentId) -> InstrumentSpec {
	match id {
		InstrumentId::OrbitState => orbit_state::spec(),
		InstrumentId::LaunchDeltaV => launch_delta_v::spec(),
		InstrumentId::LaunchAscent => launch_ascent::spec(),
		InstrumentId::BoosterReturn => booster_return::spec(),
		InstrumentId::SightHorizon => sight_horizon::spec(),
		InstrumentId::SoundArrival => sound_arrival::spec(),
		InstrumentId::SunShadow => sun_shadow::spec(),
		InstrumentId::MotionTravel => motion_travel::spec(),
		InstrumentId::ReentryHeating => reentry_heating::spec(),
		InstrumentId::FallBallistic => fall_ballistic::spec(),
		InstrumentId::BlastEffects => blast_effects::spec(),
		InstrumentId::RouteTime => route_time::spec(),
		InstrumentId::FlowCapacity => flow_capacity::spec(),
		InstrumentId::SightObstruction => sight_obstruction::spec(),
		InstrumentId::TimelineOrder => timeline_order::spec(),
	}
}

/// The specifications of every instrument.
pub fn catalogue() -> Vec<InstrumentSpec> {
	InstrumentId::ALL.into_iter().map(describe).collect()
}

/// Every value of the input `key` at which the verdict of instrument `id` can change, when
/// that can be solved exactly from the other values in `values` (a full set, as in
/// [`Finding::inputs`]). `None` means the instrument has no exact solution for this input and
/// [`crate::break_point`] must scan for it instead.
///
/// Only the instruments whose verdict is one simple comparison have one: today `sound.arrival`,
/// for its distance and delay.
pub fn exact_change_points(id: InstrumentId, key: &str, values: &Inputs) -> Option<Vec<f64>> {
	match id {
		InstrumentId::SoundArrival => sound_arrival::change_points(key, &values.0),
		_ => None,
	}
}

/// Run one instrument. Inputs left out take the reported value if the instrument has one,
/// otherwise the most likely value. Values outside the hard range are refused.
///
/// # Errors
///
/// Returns [`EngineError`] for unknown keys, non-finite values, values outside the hard
/// range, and combinations of values that make no physical sense.
pub fn evaluate(id: InstrumentId, inputs: &Inputs) -> Result<Finding> {
	let spec = describe(id);
	evaluate_with(&spec, inputs)
}

/// Like [`evaluate`], but with a spec you already have (saves rebuilding it in a loop).
///
/// # Errors
///
/// As for [`evaluate`].
pub fn evaluate_with(spec: &InstrumentSpec, inputs: &Inputs) -> Result<Finding> {
	let resolved = Resolved::new(spec.id.as_str(), &spec.inputs, inputs)?;
	match spec.id {
		InstrumentId::OrbitState => orbit_state::run(&resolved, &spec.limits),
		InstrumentId::LaunchDeltaV => launch_delta_v::run(&resolved, &spec.limits),
		InstrumentId::LaunchAscent => launch_ascent::run(&resolved, &spec.limits),
		InstrumentId::BoosterReturn => booster_return::run(&resolved, &spec.limits),
		InstrumentId::SightHorizon => sight_horizon::run(&resolved, &spec.limits),
		InstrumentId::SoundArrival => sound_arrival::run(&resolved, &spec.limits),
		InstrumentId::SunShadow => sun_shadow::run(&resolved, &spec.limits),
		InstrumentId::MotionTravel => motion_travel::run(&resolved, &spec.limits),
		InstrumentId::ReentryHeating => reentry_heating::run(&resolved, &spec.limits),
		InstrumentId::FallBallistic => fall_ballistic::run(&resolved, &spec.limits),
		InstrumentId::BlastEffects => blast_effects::run(&resolved, &spec.limits),
		InstrumentId::RouteTime => route_time::run(&resolved, &spec.limits),
		InstrumentId::FlowCapacity => flow_capacity::run(&resolved, &spec.limits),
		InstrumentId::SightObstruction => sight_obstruction::run(&resolved, &spec.limits),
		InstrumentId::TimelineOrder => timeline_order::run(&resolved, &spec.limits),
	}
}
