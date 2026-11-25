//! Calibration cases: things that happened, and things that could not have, run through the
//! instruments.
//!
//! The engine's rule is that a confident verdict must never contradict something that demonstrably
//! happened. This module is how that rule is kept: for every instrument that can answer *Breaks*,
//! [`cases`] holds at least one real, sourced case that it must report as consistent, and at least
//! one counterfactual, a small change that makes the case impossible, that it must report as
//! *Breaks*. A few cases record where the model honestly cannot decide (*Can't tell*).
//!
//! Each case names its source. Inputs that the source does not give are estimates and say so in
//! the notes. The test suite in `tests/calibration.rs` runs every case; the `calibration` example
//! prints the table.

use crate::error::Result;
use crate::finding::Finding;
use crate::finding::Verdict;
use crate::geo::distance;
use crate::input::Inputs;
use crate::input::Source;
use crate::instrument::InstrumentId;
use crate::instrument::evaluate;
use crate::instruments::sun_shadow::epoch_seconds;
use crate::math::rad;
use crate::vehicles;

/// What a case must come out as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Expectation {
	/// Holds or Strained: something real, so the engine must not say it breaks.
	Consistent,
	/// Breaks: a counterfactual that could not have happened.
	Breaks,
	/// Can't tell: the model cannot separate the two within its own error.
	CantTell,
}

impl Expectation {
	/// Whether a verdict meets this expectation.
	pub fn met_by(self, v: Verdict) -> bool {
		match self {
			Self::Consistent => v.is_consistent(),
			Self::Breaks => v == Verdict::Breaks,
			Self::CantTell => v == Verdict::CantTell,
		}
	}

	/// A plain word for tables.
	pub fn label(self) -> &'static str {
		match self {
			Self::Consistent => "consistent",
			Self::Breaks => "breaks",
			Self::CantTell => "can't tell",
		}
	}
}

/// One calibration case.
#[derive(Debug, Clone)]
pub struct Case {
	/// A short stable id.
	pub id: &'static str,
	/// The instrument it runs.
	pub instrument: InstrumentId,
	/// What it is, in a line.
	pub title: &'static str,
	/// What the engine must say.
	pub expect: Expectation,
	/// The inputs (every other input takes its default).
	pub inputs: Inputs,
	/// Where the real figures come from.
	pub source: Source,
	/// What is an estimate, and anything a reader should doubt.
	pub note: &'static str,
}

/// A case after it has been run.
#[derive(Debug, Clone)]
pub struct Checked {
	/// The finding.
	pub finding: Finding,
	/// Whether the verdict is the one expected.
	pub passed: bool,
}

impl Case {
	/// Run the case.
	///
	/// # Errors
	///
	/// Returns the instrument's error if the inputs are refused, which would be a bug in the case.
	pub fn check(&self) -> Result<Checked> {
		let finding = evaluate(self.instrument, &self.inputs)?;
		let passed = self.expect.met_by(finding.verdict);
		Ok(Checked { finding, passed })
	}
}

fn wiki(label: &str, page: &str) -> Source {
	Source::new(label, &format!("https://en.wikipedia.org/wiki/{page}"))
}

fn case(
	id: &'static str,
	instrument: InstrumentId,
	title: &'static str,
	expect: Expectation,
	inputs: Inputs,
	source: Source,
	note: &'static str,
) -> Case {
	Case {
		id,
		instrument,
		title,
		expect,
		inputs,
		source,
		note,
	}
}

/// Every calibration case.
pub fn cases() -> Vec<Case> {
	let mut all = Vec::new();
	all.extend(orbit_cases());
	all.extend(launch_cases());
	all.extend(booster_cases());
	all.extend(observation_cases());
	all.extend(entry_cases());
	all.extend(fall_cases());
	all.extend(blast_cases());
	all.extend(ground_cases());
	all
}

/// The cases for one instrument.
pub fn cases_for(id: InstrumentId) -> Vec<Case> {
	cases().into_iter().filter(|c| c.instrument == id).collect()
}

fn orbit_cases() -> Vec<Case> {
	let iss = || {
		Inputs::new()
			.with("altitude", 417_500.0)
			.with("speed", 7_670.0)
			.with("flight_path_angle", 0.0)
	};
	vec![
		case(
			"orbit-iss",
			InstrumentId::OrbitState,
			"The International Space Station at 413 by 422 km and 7.67 km/s",
			Expectation::Consistent,
			iss(),
			wiki(
				"Wikipedia, International Space Station: perigee 413 km, apogee 422 km, 7.67 km/s",
				"International_Space_Station",
			),
			"The mean of the perigee and apogee height is used with the published speed and level flight.",
		),
		case(
			"orbit-iss-too-slow",
			InstrumentId::OrbitState,
			"The same height at 6.0 km/s, which falls back within one lap",
			Expectation::Breaks,
			iss().with("speed", 6_000.0),
			wiki(
				"Wikipedia, International Space Station",
				"International_Space_Station",
			),
			"A counterfactual: a craft at the Station's height but 1.67 km/s slower is on a path that dips into the air.",
		),
	]
}

fn launch_cases() -> Vec<Case> {
	use InstrumentId::LaunchAscent;
	use InstrumentId::LaunchDeltaV;
	let dv = |p: &vehicles::VehiclePreset| p.inputs_for(LaunchDeltaV);
	let asc = |p: &vehicles::VehiclePreset| p.inputs_for(LaunchAscent);
	let f9 = vehicles::falcon_9_block_5();
	let soyuz = vehicles::soyuz_2_1a();
	let ariane = vehicles::ariane_5_eca();
	let shuttle = vehicles::space_shuttle();
	let saturn = vehicles::saturn_v();
	let times = |k: f64, i: Inputs| {
		let p = i.get("payload_mass").unwrap_or(0.0);
		i.with("payload_mass", k * p)
	};
	let double = |i: Inputs| times(2.0, i);
	let f9_expended = |i: Inputs| i.with("payload_mass", 22_800.0);
	let saturn_ascent = || {
		asc(&saturn)
			.with("target_perigee_altitude", 185_000.0)
			.with("target_apogee_altitude", 185_000.0)
	};
	vec![
		case(
			"delta-v-falcon-9",
			LaunchDeltaV,
			"Falcon 9 Block 5 puts 22.8 t into low orbit with the first stage thrown away",
			Expectation::Consistent,
			f9_expended(dv(&f9)),
			wiki(
				"Wikipedia, Falcon 9 Block 5: 22 800 kg to LEO expended",
				"Falcon_9_Block_5",
			),
			"Stage data from the same page; losses are the instrument's default ranges.",
		),
		case(
			"delta-v-falcon-9-double",
			LaunchDeltaV,
			"The same Falcon 9 with twice that payload",
			Expectation::Breaks,
			double(f9_expended(dv(&f9))),
			wiki("Wikipedia, Falcon 9 Block 5", "Falcon_9_Block_5"),
			"A counterfactual: 45.6 t is twice the published capacity.",
		),
		case(
			"delta-v-soyuz",
			LaunchDeltaV,
			"Soyuz-2.1a puts 7.43 t into a 240 km, 51.6 degree orbit from Baikonur",
			Expectation::Consistent,
			dv(&soyuz),
			wiki(
				"Wikipedia, Soyuz-2: 7 430 kg to a 240 km, 51.6 degree orbit",
				"Soyuz-2",
			),
			"Strap-on boosters are folded into serial stages (see the preset). The published payload excludes a fairing that the model carries to orbit, so it is cautious.",
		),
		case(
			"delta-v-soyuz-double",
			LaunchDeltaV,
			"The same Soyuz with twice that payload",
			Expectation::Breaks,
			double(dv(&soyuz)),
			wiki("Wikipedia, Soyuz-2", "Soyuz-2"),
			"A counterfactual.",
		),
		case(
			"delta-v-ariane-5",
			LaunchDeltaV,
			"Ariane 5 ECA puts 10.9 t into a geostationary transfer orbit from Kourou",
			Expectation::Consistent,
			dv(&ariane),
			wiki("Wikipedia, Ariane 5: 10 865 kg to GTO (ECA)", "Ariane_5"),
			"The transfer orbit's low point and tilt are estimates (a 250 km by 35 786 km orbit tilted 6 degrees); the page gives none.",
		),
		case(
			"delta-v-ariane-5-double",
			LaunchDeltaV,
			"The same Ariane 5 ECA with twice that payload",
			Expectation::Breaks,
			double(dv(&ariane)),
			wiki("Wikipedia, Ariane 5", "Ariane_5"),
			"A counterfactual.",
		),
		case(
			"delta-v-shuttle",
			LaunchDeltaV,
			"The Space Shuttle puts the orbiter and 24.3 t of cargo into a 204 km orbit",
			Expectation::Consistent,
			dv(&shuttle),
			wiki(
				"Wikipedia, Space Shuttle and Space Shuttle orbiter: 78 t orbiter, 24 310 kg of cargo, 204 km",
				"Space_Shuttle",
			),
			"The orbiter's own fuel for the last part of the climb is not modelled, so the budget is cautious.",
		),
		case(
			"delta-v-shuttle-double",
			LaunchDeltaV,
			"The same Shuttle carrying twice the weight of orbiter and cargo",
			Expectation::Breaks,
			double(dv(&shuttle)),
			wiki("Wikipedia, Space Shuttle", "Space_Shuttle"),
			"A counterfactual.",
		),
		case(
			"ascent-falcon-9",
			LaunchAscent,
			"Falcon 9 Block 5 flies 22.8 t to a 200 km orbit",
			Expectation::Consistent,
			f9_expended(asc(&f9)),
			wiki("Wikipedia, Falcon 9 Block 5", "Falcon_9_Block_5"),
			"Steering is re-planned for the inputs; the first-stage figures are the published ones.",
		),
		case(
			"ascent-falcon-9-double",
			LaunchAscent,
			"The same Falcon 9 flown with twice that payload",
			Expectation::Breaks,
			double(f9_expended(asc(&f9))),
			wiki("Wikipedia, Falcon 9 Block 5", "Falcon_9_Block_5"),
			"A counterfactual.",
		),
		case(
			"ascent-saturn-v",
			LaunchAscent,
			"Saturn V flies the Apollo payload of 43.5 t to a 185 km orbit",
			Expectation::Consistent,
			saturn_ascent(),
			wiki("Wikipedia, Saturn V; NASA Apollo press kits", "Saturn_V"),
			"The orbit is the Apollo parking orbit height.",
		),
		case(
			"ascent-saturn-v-overloaded",
			LaunchAscent,
			"The same Saturn V flown with a payload of 300 t, more than twice the roughly 140 t it could put into low orbit",
			Expectation::Breaks,
			saturn_ascent().with("payload_mass", 300_000.0),
			wiki(
				"Wikipedia, Saturn V: about 140 t to low Earth orbit including the spent third stage",
				"Saturn_V",
			),
			"A counterfactual: the capacity figure counts the spent third stage as part of the payload, and the Apollo payload (43.5 t) was a lunar one. The ascent check breaks a missed orbit only when the propellant could not reach the orbit's energy even with no losses; at 200 t the stack could still give about 8.4 km/s against the 7.6 km/s that needs, so a counterfactual that can break has to be heavier than that.",
		),
		case(
			"ascent-soyuz",
			LaunchAscent,
			"Soyuz-2.1a flies 7.43 t to a 240 km, 51.6 degree orbit from Baikonur",
			Expectation::Consistent,
			asc(&soyuz),
			wiki("Wikipedia, Soyuz-2", "Soyuz-2"),
			"Strap-on boosters are folded into serial stages.",
		),
		case(
			"ascent-soyuz-double",
			LaunchAscent,
			"The same Soyuz flown with three times that payload",
			Expectation::Breaks,
			times(3.0, asc(&soyuz)),
			wiki("Wikipedia, Soyuz-2", "Soyuz-2"),
			"A counterfactual. With twice the payload the stack could still give about 8.2 km/s against the 7.7 km/s a flight with no losses needs, which the ascent check cannot rule out.",
		),
		case(
			"ascent-shuttle",
			LaunchAscent,
			"The Space Shuttle flies the orbiter and 24.3 t of cargo to a 204 km orbit",
			Expectation::Consistent,
			asc(&shuttle),
			wiki(
				"Wikipedia, Space Shuttle and its solid rocket boosters, external tank and main engines",
				"Space_Shuttle",
			),
			"Booster and tank burn together, folded into serial stages; the answer is close to the edge, as a real Shuttle's was.",
		),
		case(
			"ascent-shuttle-double",
			LaunchAscent,
			"The same Shuttle flown with three times the weight of orbiter and cargo",
			Expectation::Breaks,
			times(3.0, asc(&shuttle)),
			wiki("Wikipedia, Space Shuttle", "Space_Shuttle"),
			"A counterfactual. With twice the weight the stack could still give about 7.74 km/s against the 7.62 km/s a flight with no losses needs, which the ascent check cannot rule out.",
		),
	]
}

fn booster_cases() -> Vec<Case> {
	use InstrumentId::BoosterReturn;
	let sh = vehicles::super_heavy_block_1_2();
	let f9 = vehicles::falcon_9_rtls();
	let shi = || sh.inputs_for(BoosterReturn);
	let f9i = || f9.inputs_for(BoosterReturn);
	let f7 = || {
		Source::new(
			"Wikipedia, Starship flight tests 5, 7 and 8; SpaceX on Flight 7 (peak 90 km, 60+ km downrange, landing burn within 40 m of target)",
			"https://en.wikipedia.org/wiki/Starship_flight_test_7",
		)
	};
	vec![
		case(
			"booster-super-heavy-5",
			BoosterReturn,
			"Super Heavy B12 returns to the tower and is caught on Starship flight 5 (Block 1, Raptor 2)",
			Expectation::Consistent,
			shi().with("boostback_engines", 10.0),
			wiki(
				"Wikipedia, Starship flight test 5: boostback 56 s, landing burn 24 s, catch at T+6:54",
				"Starship_flight_test_5",
			),
			"Staging speed and height are from flight 2 and flight 5; the propellant left, the staging angle, the throttle floor and the drag fits are estimates (see the preset).",
		),
		case(
			"booster-super-heavy-7",
			BoosterReturn,
			"Super Heavy B14 is caught on Starship flight 7 (Block 2, Raptor 2)",
			Expectation::Consistent,
			shi()
				.with("boostback_engines", 9.0)
				.with("propellant_at_staging", 480_000.0),
			f7(),
			"Nine of ten engines relit for the boostback.",
		),
		case(
			"booster-super-heavy-8",
			BoosterReturn,
			"Super Heavy B15 is caught on Starship flight 8 despite two boostback engines failing",
			Expectation::Consistent,
			shi()
				.with("boostback_engines", 8.0)
				.with("propellant_at_staging", 520_000.0),
			wiki(
				"Wikipedia, Starship flight test 8: 8 of 10 engines reignited, boostback ran to T+4:06, catch at T+7:02",
				"Starship_flight_test_8",
			),
			"Eight of ten engines relit, so the boostback took longer; the propellant left is an estimate and a little more than flight 7 is taken.",
		),
		case(
			"booster-super-heavy-half-propellant",
			BoosterReturn,
			"The same Super Heavy with half the propellant left at separation",
			Expectation::CantTell,
			shi().with("propellant_at_staging", 225_000.0),
			f7(),
			"A counterfactual that the model cannot decide: with the most generous honest choices the return just fits, with the usual ones it does not.",
		),
		case(
			"booster-super-heavy-low-propellant",
			BoosterReturn,
			"The same Super Heavy with a third of the propellant left at separation",
			Expectation::Breaks,
			shi().with("propellant_at_staging", 150_000.0),
			f7(),
			"A counterfactual.",
		),
		case(
			"booster-super-heavy-fast-staging",
			BoosterReturn,
			"The same Super Heavy separating at 3.6 km/s and 200 km downrange, far faster and farther out than any return to the launch site",
			Expectation::Breaks,
			shi()
				.with("staging_speed", 3_600.0)
				.with("staging_downrange", 200_000.0),
			wiki(
				"Wikipedia, SpaceX reusable launch system development program: separation at 8 000 to 9 000 km/h on flights where return to the launch site was not possible",
				"SpaceX_reusable_launch_system_development_program",
			),
			"A counterfactual: much faster and farther out than any return to the launch site.",
		),
		case(
			"booster-falcon-9-rtls",
			BoosterReturn,
			"A Falcon 9 first stage returns to Landing Zone 1 (boostback, entry burn, landing burn)",
			Expectation::Consistent,
			f9i(),
			wiki(
				"Wikipedia, SpaceX reusable launch system development program: separation at close to 6 000 km/h on the first return flight",
				"SpaceX_reusable_launch_system_development_program",
			),
			"Stage masses are published; the propellant kept for the return and the staging height and angle are estimates (see the preset).",
		),
		case(
			"booster-falcon-9-half-propellant",
			BoosterReturn,
			"The same Falcon 9 stage with half the propellant kept for the return",
			Expectation::Breaks,
			f9i().with("propellant_at_staging", 32_500.0),
			wiki("Wikipedia, Falcon 9 Block 5", "Falcon_9_Block_5"),
			"A counterfactual.",
		),
		case(
			"booster-falcon-9-fast-staging",
			BoosterReturn,
			"The same Falcon 9 stage separating at 2.4 km/s and 90 km downrange, as on a drone-ship mission",
			Expectation::Breaks,
			f9i()
				.with("staging_speed", 2_400.0)
				.with("staging_downrange", 90_000.0),
			wiki(
				"Wikipedia, SpaceX reusable launch system development program: separation at 8 000 to 9 000 km/h, where return to the launch site was not possible",
				"SpaceX_reusable_launch_system_development_program",
			),
			"A counterfactual.",
		),
	]
}

fn observation_cases() -> Vec<Case> {
	use InstrumentId::MotionTravel;
	use InstrumentId::SightHorizon;
	use InstrumentId::SoundArrival;
	use InstrumentId::SunShadow;
	let finestrelles = || {
		Inputs::new()
			.with("observer_height", 2_827.7)
			.with("target_height", 3_883.0)
			.with("distance", 443_000.0)
			.with("refraction_coefficient", 0.20)
	};
	let chelyabinsk = || {
		Inputs::new()
			.with(
				"distance",
				(40_000.0_f64.powi(2) + 29_700.0_f64.powi(2)).sqrt(),
			)
			.with("delay", 160.0)
			.with("delay_timing_tolerance", 17.0)
			.with("air_temperature", 245.0)
	};
	let alexandria = || {
		Inputs::new()
			.with("time", epoch_seconds(2026, 6, 21, 10, 0, 0))
			.with("latitude", rad(31.2))
			.with("longitude", rad(29.9))
			.with("object_height", 1.0)
			.with("observed_shadow_length", rad(7.2).tan())
			.with("observed_shadow_bearing", 0.0)
			.with("bearing_tolerance", rad(10.0))
			.with("length_tolerance", 0.15)
	};
	// A marathon on a straight line along the equator, 42.195 km long.
	let marathon = |seconds: f64| {
		Inputs::new()
			.with("from_latitude", 0.0)
			.with("from_longitude", 0.0)
			.with("to_latitude", 0.0)
			.with("to_longitude", 42_195.0 / crate::math::R_EARTH)
			.with("time_available", seconds)
			.with("route_factor", 1.0)
			.with("mode", 2.0)
	};
	let jfk_lhr = |seconds: f64, mode: f64| {
		Inputs::new()
			.with("from_latitude", rad(40.6398))
			.with("from_longitude", rad(-73.7789))
			.with("to_latitude", rad(51.4706))
			.with("to_longitude", rad(-0.4619))
			.with("time_available", seconds)
			.with("mode", mode)
	};
	let _ = distance;
	vec![
		case(
			"sight-finestrelles-gaspard",
			SightHorizon,
			"Pic Gaspard (3 883 m) photographed from Pic de Finestrelles (2 826 m), 443 km away",
			Expectation::Consistent,
			finestrelles(),
			wiki(
				"Wikipedia, Pic Gaspard and Pic de Finestrelles: photographed on 16 July 2016 from 443 km",
				"Pic_Gaspard",
			),
			"The refraction coefficient is the top of the plausible range, 0.20: the sightline needed unusually strong bending of light by a temperature inversion, as a terrain model cited in the search results said.",
		),
		case(
			"sight-too-far",
			SightHorizon,
			"The same two peaks said to be seen from 520 km",
			Expectation::Breaks,
			finestrelles().with("distance", 520_000.0),
			wiki("Wikipedia, Pic Gaspard", "Pic_Gaspard"),
			"A counterfactual: beyond the reach even with the strongest plausible bending.",
		),
		case(
			"sound-chelyabinsk",
			SoundArrival,
			"The shock wave of the Chelyabinsk meteor reaches the city 2 min 23 s to 2 min 57 s after the flash",
			Expectation::Consistent,
			chelyabinsk(),
			wiki(
				"Wikipedia, Chelyabinsk meteor: burst about 30 km up and 40 km south of the city; shock wave 2 min 23 s to 2 min 57 s later",
				"Chelyabinsk_meteor",
			),
			"The slant distance is worked out from the 29.7 km height and 40 km ground distance; the air temperature is the engine's estimate of the average along the path (270 K at the ground, 225 K at 30 km); the delay is the midpoint of the published range with its half-width as the timing allowance.",
		),
		case(
			"sound-chelyabinsk-too-quick",
			SoundArrival,
			"The same event with the sound said to arrive after 40 s",
			Expectation::Breaks,
			chelyabinsk()
				.with("delay", 40.0)
				.with("delay_timing_tolerance", 2.0),
			wiki("Wikipedia, Chelyabinsk meteor", "Chelyabinsk_meteor"),
			"A counterfactual.",
		),
		case(
			"sun-eratosthenes",
			SunShadow,
			"At noon at the summer solstice a vertical rod at Alexandria casts a shadow of 7.2 degrees",
			Expectation::Consistent,
			alexandria(),
			wiki(
				"Wikipedia, Eratosthenes: a shadow angle of about 7.2 degrees at Alexandria",
				"Eratosthenes",
			),
			"Run for the solstice of 2026 at 10:00 UTC (solar noon at 29.9 degrees east), since the instrument's dates start in 1900; the Sun's declination is a third of a degree less than in 240 BC, so the computed angle is about 7.8 degrees.",
		),
		case(
			"sun-eratosthenes-wrong-latitude",
			SunShadow,
			"The same shadow and time said to be seen at 45 degrees north",
			Expectation::Breaks,
			alexandria().with("latitude", rad(45.0)),
			wiki("Wikipedia, Eratosthenes", "Eratosthenes"),
			"A counterfactual: at that latitude the noon sun is far lower and the shadow far longer.",
		),
		case(
			"motion-marathon",
			MotionTravel,
			"Kelvin Kiptum runs the Chicago marathon in 2:00:35",
			Expectation::Consistent,
			marathon(7_235.0),
			wiki(
				"Wikipedia, Kelvin Kiptum: 2:00:35 at the Chicago Marathon, 8 October 2023, ratified as a world record on 6 February 2024",
				"Kelvin_Kiptum",
			),
			"The course is taken as a straight 42.195 km. Expected before running: a ratified run must not break. It is not the record the ceiling is built from (that is Sabastian Sawe's later 1:59:30), so the case can fail: it needs about 98% of the ceiling, and a ceiling 2% lower would break it.",
		),
		case(
			"motion-marathon-too-fast",
			MotionTravel,
			"The same distance run in 1:30:00",
			Expectation::Breaks,
			marathon(5_400.0),
			wiki("Wikipedia, Kelvin Kiptum", "Kelvin_Kiptum"),
			"A counterfactual.",
		),
		case(
			"motion-concorde",
			MotionTravel,
			"Concorde flies from New York to London in 2 h 52 min 59 s",
			Expectation::Consistent,
			jfk_lhr(10_379.0, 7.0),
			wiki(
				"Wikipedia, Concorde: British Airways G-BOAD, 7 February 1996, 2 hours 52 minutes 59 seconds",
				"Concorde",
			),
			"The airports' coordinates are rounded to a hundredth of a degree and were not re-read from the airport pages.",
		),
		case(
			"motion-concorde-as-airliner",
			MotionTravel,
			"The same crossing flown by an ordinary subsonic airliner",
			Expectation::Breaks,
			jfk_lhr(10_379.0, 6.0),
			wiki("Wikipedia, Concorde", "Concorde"),
			"A counterfactual.",
		),
	]
}

fn entry_cases() -> Vec<Case> {
	use InstrumentId::ReentryHeating;
	let stardust = || {
		Inputs::new()
			.with("entry_speed", 12_800.0)
			.with("entry_angle", rad(8.21))
			.with("mass", 45.8)
			.with("diameter", 0.811)
			.with("drag_coefficient", 1.0)
			.with("nose_radius", 0.2286)
			.with("lift_to_drag", 0.0)
			.with("shield", 5.0)
			.with("deceleration_limit", 100.0 * crate::math::G0)
	};
	let apollo = || {
		Inputs::new()
			.with("entry_speed", 11_032.0)
			.with("entry_angle", rad(6.48))
			.with("mass", 5_560.0)
			.with("diameter", 3.9)
			.with("drag_coefficient", 1.3)
			.with("nose_radius", 4.7)
			.with("lift_to_drag", 0.3)
			.with("shield", 5.0)
	};
	let shuttle = || {
		Inputs::new()
			.with("entry_speed", 7_850.0)
			.with("entry_angle", rad(1.2))
			.with("mass", 95_000.0)
			.with("diameter", 17.8)
			.with("drag_coefficient", 0.8)
			.with("nose_radius", 0.6)
			.with("lift_to_drag", 1.0)
			.with("shield", 3.0)
	};
	vec![
		case(
			"entry-stardust",
			ReentryHeating,
			"The Stardust sample capsule returns at 12.8 km/s, 8.2 degrees below the horizon",
			Expectation::Consistent,
			stardust(),
			wiki(
				"Wikipedia, Stardust (spacecraft): 12.9 km/s, peak deceleration 34 g, PICA shield sized for 1.2 kW/cm²; mass 45.8 kg and nose radius 0.2286 m from NASA papers read in search summaries",
				"Stardust_(spacecraft)",
			),
			"The drag coefficient is an estimate (1.0 for a sphere-cone); the model's peak deceleration and heating are compared with the published 34 g and 942 W/cm² in the tests. Radiative heating, a fifth to a third more at this speed, is not modelled.",
		),
		case(
			"entry-stardust-with-tiles",
			ReentryHeating,
			"The same capsule with Space Shuttle tiles instead of an ablator",
			Expectation::Breaks,
			stardust().with("shield", 2.0),
			wiki(
				"Wikipedia, Space Shuttle thermal protection system: tiles protect up to 1 260 °C",
				"Space_Shuttle_thermal_protection_system",
			),
			"A counterfactual.",
		),
		case(
			"entry-apollo-11",
			ReentryHeating,
			"Apollo 11's command module returns from the Moon at 11.0 km/s, 6.5 degrees below the horizon",
			Expectation::Consistent,
			apollo(),
			wiki(
				"Wikipedia, Apollo command and service module: 5 560 kg, 3.9 m; Apollo 11 flight journal: 36 194 ft/s at 400 000 ft, flight-path angle −6.48 degrees, peak 6.5 g",
				"Apollo_command_and_service_module",
			),
			"The drag coefficient (1.3), the nose radius (the curvature of the heat shield, 4.7 m) and the lift-to-drag ratio (0.3) are estimates; the model flies full lift up, so its peak deceleration is above the published 6.5 g.",
		),
		case(
			"entry-apollo-11-bare-skin",
			ReentryHeating,
			"The same capsule with a bare aluminium skin",
			Expectation::Breaks,
			apollo().with("shield", 1.0),
			wiki("Wikipedia, Aluminium: melts at 660 °C", "Aluminium"),
			"A counterfactual.",
		),
		case(
			"entry-shuttle",
			ReentryHeating,
			"The Space Shuttle returns from low orbit at 7.85 km/s, 1.2 degrees below the horizon",
			Expectation::Consistent,
			shuttle(),
			wiki(
				"Wikipedia, Space Shuttle thermal protection system: carbon–carbon nose cap saw 1 650 °C; entry interface 122 km, 7.85 km/s, −1.2 degrees (FAA and NASA documents)",
				"Space_Shuttle_thermal_protection_system",
			),
			"The orbiter's mass, reference area, drag coefficient, lift-to-drag ratio and nose radius are estimates.",
		),
		case(
			"entry-shuttle-with-tiles-on-the-nose",
			ReentryHeating,
			"The same orbiter with ceramic tiles on its nose instead of carbon–carbon",
			Expectation::Breaks,
			shuttle().with("shield", 2.0),
			wiki(
				"Wikipedia, Space Shuttle thermal protection system: tiles protect up to 1 260 °C, carbon–carbon was used where it is hotter",
				"Space_Shuttle_thermal_protection_system",
			),
			"A counterfactual: this is why the nose cap and wing edges are carbon–carbon.",
		),
	]
}

fn fall_cases() -> Vec<Case> {
	use InstrumentId::FallBallistic;
	let jump = || {
		Inputs::new()
			.with("release_height", 38_969.0)
			.with("mass", 118.0)
			.with("frontal_area", 0.9)
			.with("drag_coefficient", 0.9)
			.with("ballistic_uncertainty", 0.5)
			.with("wind_along_path", 0.0)
	};
	vec![
		case(
			"fall-baumgartner",
			FallBallistic,
			"Felix Baumgartner steps off at 38 969 m and reaches 1 357.6 km/h",
			Expectation::Consistent,
			jump()
				.with("claimed_peak_speed", 377.1)
				.with("claim_tolerance", 0.02),
			wiki(
				"Wikipedia, Red Bull Stratos: exit at 38 969 m, 1 357.64 km/h (Mach 1.25) after about 40 s at about 30 km",
				"Red_Bull_Stratos",
			),
			"The jumper-and-suit mass (118 kg) and the drag area (0.9 m² at a drag coefficient of 0.9) are estimates; the page gives neither. Their wide bracket (50%) is the ballistic uncertainty.",
		),
		case(
			"fall-baumgartner-too-slow",
			FallBallistic,
			"The same jump said to peak at only 150 m/s",
			Expectation::Breaks,
			jump()
				.with("claimed_peak_speed", 150.0)
				.with("claim_tolerance", 0.02),
			wiki("Wikipedia, Red Bull Stratos", "Red_Bull_Stratos"),
			"A counterfactual: from that height no body of this mass could fall that slowly.",
		),
		case(
			"fall-baumgartner-too-fast",
			FallBallistic,
			"The same jump said to peak at 600 m/s",
			Expectation::Breaks,
			jump()
				.with("claimed_peak_speed", 600.0)
				.with("claim_tolerance", 0.02),
			wiki("Wikipedia, Red Bull Stratos", "Red_Bull_Stratos"),
			"A counterfactual.",
		),
	]
}

fn blast_cases() -> Vec<Case> {
	use InstrumentId::BlastEffects;
	let beirut = || {
		Inputs::new()
			.with("tnt_mass", 1.1e6)
			.with("on_the_ground", 1.0)
	};
	vec![
		case(
			"blast-beirut-windows",
			BlastEffects,
			"Beirut port, 4 August 2020 (up to 1.1 kt of TNT): homes damaged as far as 10 km",
			Expectation::Consistent,
			beirut().with("claimed_window_distance", 10_000.0),
			wiki(
				"Wikipedia, 2020 Beirut explosion: 0.5 to 1.1 kt of TNT; homes damaged as far as 10 km",
				"2020_Beirut_explosion",
			),
			"The top of the published range of the yield (1.1 kt) is used; a smaller yield reaches less far.",
		),
		case(
			"blast-beirut-heard",
			BlastEffects,
			"The same explosion heard in Cyprus, 240 km away",
			Expectation::Consistent,
			beirut().with("claimed_heard_distance", 240_000.0),
			wiki(
				"Wikipedia, 2020 Beirut explosion: felt in northern Israel and Cyprus, 240 km away",
				"2020_Beirut_explosion",
			),
			"Judged generously: far sound is not absorbed in the model.",
		),
		case(
			"blast-beirut-windows-too-far",
			BlastEffects,
			"The same explosion said to have broken windows at 100 km",
			Expectation::Breaks,
			beirut().with("claimed_window_distance", 100_000.0),
			wiki("Wikipedia, 2020 Beirut explosion", "2020_Beirut_explosion"),
			"A counterfactual.",
		),
		case(
			"blast-small-charge-windows",
			BlastEffects,
			"A kilogram of explosive said to have broken windows 10 km away",
			Expectation::Breaks,
			Inputs::new()
				.with("tnt_mass", 1.0)
				.with("claimed_window_distance", 10_000.0),
			wiki("Kinney–Graham scaling (arXiv 2408.04078)", "TNT_equivalent"),
			"A counterfactual: the blast of a kilogram falls to a window-breaking push within tens of metres.",
		),
	]
}

/// Events on the ground: a long drive, an evacuation, a far sight line and a pair of timestamps.
fn ground_cases() -> Vec<Case> {
	use InstrumentId::FlowCapacity;
	use InstrumentId::RouteTime;
	use InstrumentId::SightObstruction;
	use InstrumentId::TimelineOrder;
	// The 1971 Cannonball run: 4 608 km in 35 h 54 min.
	let cannonball = |seconds: f64| {
		Inputs::new()
			.with("route_length", 4_608_000.0)
			.with("time_available", seconds)
			.with("mode", 4.0)
			.with("road_type", 3.0)
	};
	let one_lane = |count: f64| {
		Inputs::new()
			.with("kind", 1.0)
			.with("count", count)
			.with("time_available", 3_600.0)
			.with("lanes", 1.0)
	};
	// The 443 km sight line from Pic de Finestrelles to Pic Gaspard, with a ridge or with none.
	let gaspard = |height: f64, at: f64| {
		Inputs::new()
			.with("observer_height", 2_827.7)
			.with("target_height", 3_883.0)
			.with("distance", 443_000.0)
			.with("refraction_coefficient", 0.20)
			.with("obstruction_height", height)
			.with("obstruction_distance", at)
	};
	// The Chelyabinsk meteor's flash, about 03:20 UTC on 15 February 2013, and the shock wave that
	// came after it. The sound had 49.8 km to cover (40 km along the ground from 29.7 km up), at best
	// at 343.2 m/s, the speed of sound at 20 degrees Celsius.
	let flash = epoch_seconds(2013, 2, 15, 3, 20, 33);
	let wave = |gap: f64, uncertainty: f64| {
		Inputs::new()
			.with("first_time", flash)
			.with("second_time", flash + gap)
			.with("first_uncertainty", 1.0)
			.with("second_uncertainty", uncertainty)
			.with("min_gap", 49_800.0 / 343.2)
	};
	vec![
		case(
			"route-kiptum-chicago",
			RouteTime,
			"Kelvin Kiptum runs the Chicago marathon in 2:00:35, a world record when it was run",
			Expectation::CantTell,
			Inputs::new()
				.with("route_length", 42_195.0)
				.with("time_available", 7_235.0)
				.with("mode", 2.0),
			wiki(
				"Wikipedia, Kelvin Kiptum: 2:00:35 at the Chicago Marathon, 8 October 2023, ratified as a world record on 6 February 2024",
				"Kelvin_Kiptum",
			),
			"Expected before running: a ratified record run is far beyond an ordinary runner, so the check must call it record-level (Can't tell) and must not call it impossible. It needs 98% of the ceiling, the later 1:59:30 record plus 1%, so a ceiling taken from anything slower than the records would fail this case. The course is certified, so its length is exact.",
		),
		case(
			"route-kiptum-too-fast",
			RouteTime,
			"The same marathon said to have been run in 1:30:00",
			Expectation::Breaks,
			Inputs::new()
				.with("route_length", 42_195.0)
				.with("time_available", 5_400.0)
				.with("mode", 2.0),
			wiki(
				"Wikipedia, List of world records in athletics",
				"List_of_world_records_in_athletics",
			),
			"A counterfactual: 7.8 m/s for an hour and a half, above the 10 000 m record pace (6.37 m/s) held for a sixth of that time, even over a path 10% shorter.",
		),
		case(
			"route-paris-brest-paris",
			RouteTime,
			"A randonneur rides Paris-Brest-Paris, 1 200 km, inside its 90-hour limit",
			Expectation::Consistent,
			Inputs::new()
				.with("route_length", 1_200_000.0)
				.with("time_available", 90.0 * 3_600.0)
				.with("mode", 3.0),
			wiki(
				"Wikipedia, Paris-Brest-Paris: a 1 200 km ride with a 90-hour limit for the largest group; the clock runs continuously",
				"Paris%E2%80%93Brest%E2%80%93Paris",
			),
			"Expected before running: thousands of amateur riders finish inside the limit every edition, so it must come out consistent. The distance is the page's 1 200 km; recent editions are a little longer, which needs a little more speed.",
		),
		case(
			"route-paris-brest-paris-too-fast",
			RouteTime,
			"The same 1 200 km said to have been ridden in 18 hours",
			Expectation::Breaks,
			Inputs::new()
				.with("route_length", 1_200_000.0)
				.with("time_available", 18.0 * 3_600.0)
				.with("mode", 3.0),
			wiki("Wikipedia, Hour record", "Hour_record"),
			"A counterfactual: 18.5 m/s for 18 hours, above the hour record's 15.8 m/s held for one hour, even over a path 10% shorter.",
		),
		case(
			"route-cannonball-1971",
			RouteTime,
			"Dan Gurney and Brock Yates drive a Ferrari Daytona from New York to Los Angeles in 35 h 54 min, 4 608 km",
			Expectation::CantTell,
			cannonball(129_240.0),
			wiki(
				"Wikipedia, Cannonball Baker Sea-to-Shining-Sea Memorial Trophy Dash: 35 hours 54 minutes to travel 2,863 miles (4,608 km), about 80 mph",
				"Cannonball_Baker_Sea-to-Shining-Sea_Memorial_Trophy_Dash",
			),
			"Expected before running: an illegal record run that averaged 128 km/h for 36 hours, stops included, is not an ordinary journey, and no documented ceiling short of the land speed record bounds a car, so the honest answer is Can't tell. The distance is the page's 4 608 km; the Ferrari Daytona page gives 2 876 miles (4 628 km) for the same run.",
		),
		case(
			"route-cannonball-too-fast",
			RouteTime,
			"The same drive said to have taken 3 hours",
			Expectation::Breaks,
			cannonball(10_800.0),
			wiki(
				"Wikipedia, Land speed record: ThrustSSC, 1 227.986 km/h, 15 October 1997",
				"Land_speed_record",
			),
			"A counterfactual: 427 m/s, faster than any wheeled vehicle has ever gone, even over a path 10% shorter.",
		),
		case(
			"flow-evacuation-lane",
			FlowCapacity,
			"A lane of freeway in the Hurricane Katrina evacuation carries 1 919 vehicles in an hour",
			Expectation::Consistent,
			one_lane(1_919.0),
			Source::new(
				"Wolshon, Empirical Characterization of Mass Evacuation Traffic Flow (TRB 2008, hosted by the Louisiana Transportation Research Center): \"no locations recorded flows in excess of 2,000 vph, although a station just outside of Baton Rouge recorded a lane flow of 1,919 vph\" (I-10 at Port Allen, hourly counts; read in the paper itself, November 2026)",
				"https://www.ltrc.la.gov/pdf/2008/08-0930.PDF",
			),
			"Taken as one lane for one hour with no queue, as the paper's hourly count table gives it. Expected before running: a measured flow must come out consistent. The instrument's default capacity, 2 300 vehicles per lane per hour, is the manual's freeway figure, so the case uses 83% of it; the paper itself says the manual would have suggested 1 700 to 1 900 for these roads, so the case is a check that the default is not set too low.",
		),
		case(
			"flow-fifty-thousand-cars",
			FlowCapacity,
			"Fifty thousand cars said to have left by two lanes in an hour",
			Expectation::Breaks,
			one_lane(50_000.0).with("lanes", 2.0),
			Source::new(
				"Highway Capacity Manual, 7th ed.: a freeway lane passes at most 2 400 passenger cars per hour (read through a search summary)",
				"https://nap.nationalacademies.org/resource/26432/Highway_Capacity_Manual_Edition_7.1_Chapters.pdf",
			),
			"A counterfactual: 25 000 cars per lane per hour, one car every 0.14 seconds, against the check's generous ceiling of one a second. There is no real, sourced case for people on foot in this table: the pedestrian figures were not calibrated against a measured evacuation, and the instrument says so.",
		),
		case(
			"flow-crowd-through-a-door",
			FlowCapacity,
			"Five thousand people said to have left through a 3 m wide door in ten minutes",
			Expectation::Breaks,
			Inputs::new()
				.with("kind", 2.0)
				.with("count", 5_000.0)
				.with("time_available", 600.0)
				.with("width", 3.0),
			Source::new(
				"SFPE Handbook, hydraulic model: the greatest flow is about 1.3 persons per second per metre of effective width (read through a search summary)",
				"https://www.thunderheadeng.com/docs/2026-2/pathfinder/appendices/technical-reference/sfpe/",
			),
			"A counterfactual: even at the check's generous ceiling of 2 people a second through each metre of width, the door passes at most about 340 people a minute, and 5 000 in ten minutes needs 500.",
		),
		case(
			"obstruction-gaspard-curve-only",
			SightObstruction,
			"Pic Gaspard photographed from Pic de Finestrelles, 443 km, with nothing but the curve of the Earth in the way",
			Expectation::Consistent,
			gaspard(0.0, 220_000.0),
			wiki(
				"Wikipedia, Pic Gaspard and Pic de Finestrelles: photographed on 16 July 2016 from 443 km",
				"Pic_Gaspard",
			),
			"With no obstruction the instrument agrees with sight.horizon, which calls this case consistent at the top of the plausible bending of light (0.20): a sight line that needed unusually strong bending. Whether terrain was in the way is not given in the source.",
		),
		case(
			"obstruction-gaspard-ridge",
			SightObstruction,
			"The same sight line with a 3 500 m ridge 50 km from the observer",
			Expectation::Breaks,
			gaspard(3_500.0, 50_000.0),
			wiki("Wikipedia, Pic Gaspard", "Pic_Gaspard"),
			"A counterfactual: the line of sight is only about 1 650 m above sea level 50 km out.",
		),
		case(
			"timeline-chelyabinsk",
			TimelineOrder,
			"The Chelyabinsk meteor's shock wave is reported 2 min 40 s after its flash",
			Expectation::Consistent,
			wave(160.0, 17.0),
			wiki(
				"Wikipedia, Chelyabinsk meteor: the shock wave arrived 2 min 23 s to 2 min 57 s after the flash",
				"Chelyabinsk_meteor",
			),
			"The gap is the midpoint of the published range, with half the range as the second time's uncertainty. The absolute time of the flash is about 03:20 UTC and does not matter: only the gap does. The least gap is the 49.8 km the sound had to cover at the speed of sound at 20 degrees Celsius.",
		),
		case(
			"timeline-chelyabinsk-too-quick",
			TimelineOrder,
			"The same shock wave said to have arrived 40 s after the flash",
			Expectation::Breaks,
			wave(40.0, 2.0),
			wiki("Wikipedia, Chelyabinsk meteor", "Chelyabinsk_meteor"),
			"A counterfactual: the sound could not cover 49.8 km in 40 s.",
		),
	]
}
