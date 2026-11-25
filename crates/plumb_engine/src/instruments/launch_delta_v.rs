//! `launch.delta_v`: can this vehicle put this payload into this orbit?
//!
//! # Formulas
//!
//! * Tsiolkovsky's rocket equation for each stage, `Δv = Isp · g0 · ln(m0 / mf)`, summed
//!   (Sutton and Biblarz, *Rocket Propulsion Elements*, 9th ed., ch. 4).
//! * Speed needed at the low point of the target orbit from the vis-viva equation
//!   `v = √(μ(2/r − 1/a))`.
//! * Launch azimuth from `sin β = cos i / cos φ` (Sellers, *Understanding Space*, ch. 6), giving
//!   an eastward bonus from the Earth's spin of `ω·R·cos φ·sin β`.
//! * Required velocity change = speed at orbit − rotation bonus + gravity, drag and steering losses.
//! * Energy sets a floor under that requirement. For a craft in flight,
//!   `w = √(v² + 2μ(1/R − 1/r))` is the speed it would have at the ground with the same energy. It
//!   is never less than `v`, and it grows at most as fast as the engines accelerate the craft, so
//!   the total speed change is at least `w` at the end minus `w` at the start:
//!   `√(μ(2/R − 1/a)) − ω·R·cos φ` for an orbit of semi-major axis `a` launched from latitude `φ`.
//!   Without this floor a high orbit looks cheap, because its orbital speed is small and the
//!   energy of the climb to it is left out.
//!
//! The three losses are inputs with plausible ranges because they depend on the exact flight;
//! typical totals are 1.3 to 2.0 km/s for launches to low Earth orbit (Wertz & Larson,
//! *Space Mission Analysis and Design*, 3rd ed., table 18-6 and the discussion following it).

use crate::error::EngineError;
use crate::error::Result;
use crate::finding::Fact;
use crate::finding::Finding;
use crate::finding::FindingBuilder;
use crate::finding::Margin;
use crate::finding::Verdict;
use crate::input::InputSpec;
use crate::input::Resolved;
use crate::input::Source;
use crate::instrument::Formula;
use crate::instrument::InstrumentId;
use crate::instrument::InstrumentSpec;
use crate::instruments::stages::Stage;
use crate::instruments::stages::read_stages;
use crate::instruments::stages::stage_budget;
use crate::instruments::stages::stage_facts;
use crate::instruments::stages::stage_inputs;
use crate::instruments::wikipedia;
use crate::math::MU_EARTH;
use crate::math::OMEGA_EARTH;
use crate::math::PI;
use crate::math::R_EARTH;
use crate::math::cos;
use crate::math::rad;
use crate::math::sqrt;
use crate::math::vis_viva;
use crate::unit::Unit;
use crate::unit::pct;

const SUTTON: &str =
	"https://www.wiley.com/en-us/Rocket+Propulsion+Elements%2C+9th+Edition-p-9781118753651";

pub(crate) fn spec() -> InstrumentSpec {
	let wertz = || {
		Source::new(
			"Wertz & Larson, Space Mission Analysis and Design, 3rd ed., ch. 18 (launch losses)",
			"https://en.wikipedia.org/wiki/Space_Mission_Analysis_and_Design",
		)
	};
	let mut inputs = vec![
		InputSpec::quantity(
			"payload_mass",
			"Payload mass",
			Unit::Tonne,
			(0.0, 1.0e8),
			(17_500.0, 18_500.0, 22_800.0),
		)
		.help("The mass of what the rocket is carrying into orbit, not counting the rocket itself.")
		.source(wikipedia("Falcon_9_Block_5")),
	];
	inputs.extend(stage_inputs(false));
	inputs.extend([
		InputSpec::quantity("first_stage_vacuum_fraction", "How vacuum-like the first stage's burn is", Unit::Fraction, (0.0, 1.0), (0.4, 0.6, 0.8))
			.help("The first stage starts in thick air (low engine efficiency) and ends nearly in vacuum. This is how far, from 0 (all at sea level) to 1 (all vacuum), the stage's average efficiency sits between the two.")
			.source(Source::note("Modelling estimate: most of a first stage's burn happens above the dense air")),
		InputSpec::setting("first_stage_reserve", "Share of first-stage propellant kept for landing", Unit::Fraction, (0.0, 0.6), 0.0)
			.help("A rocket that lands itself must keep some propellant back. Zero means the stage is thrown away."),
		InputSpec::setting("launch_latitude", "Launch site latitude", Unit::Radian, (-core::f64::consts::FRAC_PI_2, core::f64::consts::FRAC_PI_2), rad(28.5))
			.help("How far north or south of the equator the rocket lifts off. The closer to the equator, the more of the Earth's spin it borrows."),
		InputSpec::setting("target_inclination", "Tilt of the target orbit", Unit::Radian, (0.0, PI), rad(28.5))
			.help("The angle between the orbit and the equator (the inclination). A launch cannot reach an orbit tilted less than the launch site's latitude without a costly turn in space."),
		InputSpec::setting("target_perigee_altitude", "Target orbit: lowest height", Unit::Kilometre, (100e3, 1.0e8), 200e3)
			.help("The height of the orbit's lowest point above the sea (perigee)."),
		InputSpec::setting("target_apogee_altitude", "Target orbit: highest height", Unit::Kilometre, (100e3, 1.0e8), 200e3)
			.help("The height of the orbit's highest point above the sea (apogee). Equal to the lowest height for a circular orbit."),
		InputSpec::quantity("gravity_loss", "Speed lost to gravity", Unit::MetrePerSecond, (0.0, 6000.0), (1000.0, 1400.0, 1900.0))
			.help("While climbing, the rocket spends part of its engine's push just holding itself up against gravity. This is the speed that costs (gravity loss).")
			.source(wertz()),
		InputSpec::quantity("drag_loss", "Speed lost to air drag", Unit::MetrePerSecond, (0.0, 3000.0), (50.0, 150.0, 300.0))
			.help("The air resists the rocket as it climbs through it; this is the speed that costs.")
			.source(wertz()),
		InputSpec::quantity("steering_loss", "Speed lost to steering", Unit::MetrePerSecond, (0.0, 3000.0), (20.0, 100.0, 300.0))
			.help("Turning the rocket from vertical to sideways, and the engine pointing slightly off the line of travel, costs some speed (steering loss).")
			.source(wertz()),
	]);
	InstrumentSpec {
		id: InstrumentId::LaunchDeltaV,
		title: "Can the fuel get it there?".to_owned(),
		question: "Does this rocket carry enough propellant to give this payload the speed an orbit needs, after losses to gravity, air and steering?".to_owned(),
		claim: "The vehicle can put this payload into this orbit: the speed its propellant can add is at least the speed the orbit needs.".to_owned(),
		inputs,
		limits: vec![
			"Only the total speed change is checked. It does not check that the engines can lift the rocket off the pad (see launch.ascent for that).".to_owned(),
			"Losses are inputs, not computed here: the real figure depends on the exact flight path.".to_owned(),
			"The first stage's engine efficiency is a single average between sea-level and vacuum values.".to_owned(),
			"Upper stages are assumed to fire in near-vacuum; stages are assumed to separate cleanly with nothing left over; the payload fairing is counted as part of the payload.".to_owned(),
			"The target orbit is reached at its lowest point; changing the plane of an orbit is not modelled.".to_owned(),
			"Earth is a sphere with a steady spin, and launch is straight to the east-north-east azimuth that gives the chosen tilt.".to_owned(),
			"For an orbit far above the Earth the speed requirement is only the least that energy allows, which no real flight achieves: the loss figures that suit a low orbit do not describe the climb to a high one, so a pass there is not a promise the rocket gets up.".to_owned(),
		],
		formulas: vec![
			Formula::new("Δv = Isp · g0 · ln(m0 / mf)", "Speed a stage adds (the rocket equation)", Source::new("Sutton & Biblarz, Rocket Propulsion Elements, 9th ed., ch. 4", SUTTON)),
			Formula::new("v = √(μ(2/r − 1/a))", "Speed at the low point of the target orbit", wikipedia("Vis-viva_equation")),
			Formula::new("sin β = cos i / cos φ;  bonus = ω·R·cos φ·sin β", "Launch direction and the push borrowed from the Earth's spin", wikipedia("Launch_azimuth")),
			Formula::new("Δv ≥ √(μ(2/R − 1/a)) − ω·R·cos φ", "Least speed change energy allows, from the ground to an orbit", Source::new("Worked out in this engine from conservation of energy, using the vis-viva speed at ground level", "https://en.wikipedia.org/wiki/Vis-viva_equation")),
		],
	}
}

/// Speed borrowed from (or lost to) the Earth's rotation for an orbit of inclination `incl`
/// launched from latitude `lat`, m/s. Fails if the orbit is tilted less than the latitude.
///
/// # Errors
///
/// Returns [`EngineError::Inconsistent`] if `incl` is smaller than the latitude, because no
/// direct launch reaches such an orbit.
pub fn rotation_bonus(lat: f64, incl: f64) -> Result<f64> {
	let c = cos(incl) / cos(lat);
	if c.abs() > 1.0 {
		return Err(EngineError::inconsistent(format!(
			"A rocket launched from {:.1}° of latitude cannot go straight into an orbit tilted only {:.1}° to the equator: an orbit passes over every latitude up to its tilt, so the tilt must be at least the latitude.",
			crate::math::deg(lat).abs(),
			crate::math::deg(incl)
		)));
	}
	Ok(OMEGA_EARTH * R_EARTH * cos(lat) * c)
}

/// The least speed change that any rocket needs to carry something from the ground to an orbit of
/// semi-major axis `a`, m/s, for a launch site at latitude `lat`. Energy alone sets it.
///
/// For a craft in flight let `E = v²/2 − μ/r` and `w = √(2(E + μ/R))`, the speed it would have at
/// the ground with the same energy. Above the ground `w ≥ v`, so `dw/dt = v·a_thrust / w` is at
/// most the thrust's acceleration, and the total speed change (the integral of that acceleration)
/// is at least `w` at the end minus `w` at the start. The start is at rest on a site that turns
/// with the Earth at `ω·R·cos φ`; the end is on the orbit, where `E = −μ/2a`. No flight plan, no
/// burn schedule and no loss gets under this, so it is the floor under any requirement.
pub fn energy_floor(a: f64, lat: f64) -> f64 {
	sqrt(MU_EARTH * (2.0 / R_EARTH - 1.0 / a)) - OMEGA_EARTH * R_EARTH * cos(lat)
}

/// The largest payload (kg) for which the total available velocity change still reaches `required`.
fn max_payload(stages: &[Stage], vac_fraction: f64, reserve: f64, required: f64) -> f64 {
	let total = |p: f64| -> f64 {
		stage_budget(stages, p, vac_fraction, reserve)
			.iter()
			.map(|s| s.dv)
			.sum()
	};
	if total(0.0) < required {
		return 0.0;
	}
	let (mut lo, mut hi) = (0.0, 1.0e8);
	for _ in 0..80 {
		let mid = 0.5 * (lo + hi);
		if total(mid) >= required {
			lo = mid;
		} else {
			hi = mid;
		}
	}
	lo
}

pub(crate) fn run(r: &Resolved, limits: &[String]) -> Result<Finding> {
	let payload = r.v("payload_mass");
	let stages = read_stages(r);
	if stages.is_empty() {
		return Err(EngineError::inconsistent(
			"the rocket has no propellant in any stage",
		));
	}
	let vac_frac = r.v("first_stage_vacuum_fraction");
	let reserve = r.v("first_stage_reserve");
	let lat = r.v("launch_latitude");
	let incl = r.v("target_inclination");
	let r_p = R_EARTH + r.v("target_perigee_altitude");
	let r_a = R_EARTH + r.v("target_apogee_altitude");
	if r_p > r_a {
		return Err(EngineError::inconsistent(
			"the lowest height of the target orbit is above its highest height",
		));
	}
	let a = 0.5 * (r_p + r_a);
	let v_orbit = vis_viva(r_p, a);
	let bonus = rotation_bonus(lat, incl)?;
	let (g, d, s) = (r.v("gravity_loss"), r.v("drag_loss"), r.v("steering_loss"));
	let losses = g + d + s;
	let mission = v_orbit + losses - bonus;
	// However small the losses entered, the requirement never drops below what energy alone demands.
	let floor = energy_floor(a, lat);
	let required = mission.max(floor);
	let floor_governs = floor > mission;
	let budget = stage_budget(&stages, payload, vac_frac, reserve);
	let available: f64 = budget.iter().map(|b| b.dv).sum();

	let sp = spec();
	let rng = |key: &str| {
		sp.inputs
			.iter()
			.find(|i| i.key == key)
			.map_or((0.0, 0.0), |i| (i.plausible.low, i.plausible.high))
	};
	let loss_low: f64 = ["gravity_loss", "drag_loss", "steering_loss"]
		.iter()
		.map(|k| rng(k).0)
		.sum();
	let loss_high: f64 = ["gravity_loss", "drag_loss", "steering_loss"]
		.iter()
		.map(|k| rng(k).1)
		.sum();

	let mut b = FindingBuilder::new(InstrumentId::LaunchDeltaV, &sp.claim);
	b.margin(Margin::new(
		"Velocity change needed against what the propellant can give",
		required,
		available,
		Unit::KilometrePerSecond,
	));
	b.fact(
		Fact::new(
			"required_delta_v",
			"Velocity change needed (delta-v)",
			required,
			Unit::KilometrePerSecond,
		)
		.between(
			(v_orbit + loss_low - bonus).max(floor),
			(v_orbit + loss_high - bonus).max(floor),
		),
	);
	b.fact(Fact::new(
		"energy_floor",
		"Least speed change any rocket needs for this orbit, with no losses at all",
		floor,
		Unit::KilometrePerSecond,
	));
	b.fact(Fact::new(
		"available_delta_v",
		"Velocity change the propellant can give",
		available,
		Unit::KilometrePerSecond,
	));
	b.fact(Fact::new(
		"orbital_speed",
		"Speed at the low point of the target orbit",
		v_orbit,
		Unit::KilometrePerSecond,
	));
	b.fact(Fact::new(
		"rotation_bonus",
		"Speed borrowed from the Earth's spin",
		bonus,
		Unit::MetrePerSecond,
	));
	b.fact(
		Fact::new(
			"total_losses",
			"Speed lost to gravity, drag and steering",
			losses,
			Unit::MetrePerSecond,
		)
		.between(loss_low, loss_high),
	);
	for f in stage_facts(&budget) {
		b.fact(f);
	}
	let mass0 = budget.first().map_or(0.0, |s| s.m0);
	b.fact(Fact::new(
		"liftoff_mass",
		"Mass at liftoff",
		mass0,
		Unit::Tonne,
	));
	let cap = max_payload(&stages, vac_frac, reserve, required);
	b.fact(Fact::new(
		"max_payload",
		"Largest payload the propellant could carry to this orbit at these loss figures",
		cap,
		Unit::Tonne,
	));

	b.assume(
		None,
		"The rocket stages cleanly and every stage burns all its (usable) propellant.",
	);
	b.assume(Some("first_stage_vacuum_fraction"), &format!("The first stage's average engine efficiency sits {} of the way from its sea-level to its vacuum value.", pct(vac_frac)));
	b.assume(
		None,
		"Gravity, drag and steering losses are the values you gave; real flights vary.",
	);
	b.assume(Some("target_inclination"), "The launch heads in the direction that puts the rocket straight into the target tilt, borrowing as much of the Earth's spin as that direction allows.");
	if floor_governs {
		b.assume(
			None,
			&format!(
				"The speed requirement used is the least that energy allows for this orbit, {}, and not the figure from the losses entered: the climb alone needs more than they add up to.",
				Unit::KilometrePerSecond.show(floor)
			),
		);
	}

	// What makes it hard, by how much of the speed budget each part takes.
	b.difficulty(
		"Orbital speed",
		"To stay up, a craft must move sideways at about 7.8 km/s (28 000 km/h) at low height: fast enough that the ground curves away beneath it as quickly as it falls.",
		v_orbit,
	);
	b.difficulty(
		"Fighting gravity on the way up",
		"The engines must hold the rocket up while they accelerate it. Every second spent climbing slowly costs about 10 m/s of speed that never reaches the orbit (gravity loss).",
		g,
	);
	b.difficulty(
		"Pushing through air",
		"Thick air low down resists the rocket (drag loss).",
		d,
	);
	b.difficulty(
		"Steering",
		"Turning from straight up to sideways takes a little speed (steering loss).",
		s,
	);
	b.difficulty(
		"The rocket equation",
		"Each extra kilogram of payload needs fuel, and that fuel needs more fuel to lift it. Speed gained grows only with the logarithm of the mass ratio, so a little more speed can mean a lot more rocket.",
		// The share of the rocket's whole reach that the requirement takes.
		0.15 * required,
	);
	if floor_governs {
		b.difficulty(
			"Climbing out of Earth's gravity well",
			"Reaching a high orbit is mostly a matter of energy, not of speed once there: even a perfect flight with no losses must give the craft the speed it would have falling from that orbit to the ground, less the launch site's own motion.",
			floor - v_orbit,
		);
	}

	let sum = move |verdict: Verdict, _m: &[Margin]| {
		let ratio = pct(if available > 0.0 {
			required / available
		} else {
			f64::INFINITY
		});
		if floor_governs {
			return match verdict {
				Verdict::Holds | Verdict::Strained => {
					format!(
						"Even a perfect flight with no losses needs at least {} of speed change for this orbit, and the propellant can add {}, so it uses {ratio} of what the rocket can give. Real flights need far more than this minimum, so this only shows that the budget clears the lowest bar physics sets.",
						Unit::KilometrePerSecond.show(floor),
						Unit::KilometrePerSecond.show(available)
					)
				}
				Verdict::Breaks => {
					format!(
						"Even a perfect flight with no losses would need at least {} of speed change for this orbit, but the propellant can add only {}: the rocket falls {} short whatever the losses. The most it could carry to this orbit is about {}.",
						Unit::KilometrePerSecond.show(floor),
						Unit::KilometrePerSecond.show(available),
						Unit::MetrePerSecond.show(required - available),
						Unit::Tonne.show(cap)
					)
				}
				Verdict::CantTell => {
					"The velocity budget could not be worked out from these values.".to_owned()
				}
			};
		}
		match verdict {
			Verdict::Holds => {
				format!(
					"The propellant can add {} against the {} the orbit needs (including {} of losses), so it uses only {ratio} of what the rocket can give.",
					Unit::KilometrePerSecond.show(available),
					Unit::KilometrePerSecond.show(required),
					Unit::KilometrePerSecond.show(losses)
				)
			}
			Verdict::Strained => {
				format!(
					"It works only near the edge: the orbit needs {} (including {} of losses) and the propellant can add {}, so it uses {ratio} of what the rocket can give.",
					Unit::KilometrePerSecond.show(required),
					Unit::KilometrePerSecond.show(losses),
					Unit::KilometrePerSecond.show(available)
				)
			}
			Verdict::Breaks => {
				format!(
					"The orbit needs {} (including {} of losses) but the propellant can add only {}: the rocket falls {} short. The most it could carry to this orbit is about {}.",
					Unit::KilometrePerSecond.show(required),
					Unit::KilometrePerSecond.show(losses),
					Unit::KilometrePerSecond.show(available),
					Unit::MetrePerSecond.show(required - available),
					Unit::Tonne.show(cap)
				)
			}
			Verdict::CantTell => {
				"The velocity budget could not be worked out from these values.".to_owned()
			}
		}
	};
	Ok(b.finish(sum, limits, r))
}
