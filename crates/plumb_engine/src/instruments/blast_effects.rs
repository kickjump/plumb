//! `blast.effects`: what an explosion of a given size does at a distance. This estimates effects
//! only, from published scaling of air-blast overpressure with distance: how hard the air is
//! pushed, how far away windows break and people are knocked down, and when the shock arrives.
//!
//! # Model
//!
//! * **Size.** The explosion is reduced to a mass of TNT, `W`. For rocket propellant the TNT
//!   mass is a *fraction of the propellant mass*, because only part of the propellant ever mixes
//!   and burns fast enough to act as an explosive: NASA's safety standard gives 10% to 20% for
//!   liquid oxygen with kerosene and a larger, less certain share for hydrogen. These figures are
//!   wide on purpose (see [`PROPELLANTS`]). The energy is `W × 4.184 MJ/kg` (the definition of TNT
//!   equivalence).
//! * **Burst on the ground.** A blast on the ground reflects off it, which acts like a
//!   larger charge: `W` is multiplied by [`SURFACE_FACTOR`].
//! * **Overpressure.** The Kinney–Graham fit to the Kingery–Bulmash and earlier data,
//!   `ΔP/P₀ = 808·[1 + (Z/4.5)²] / √{[1 + (Z/0.048)²]·[1 + (Z/0.32)²]·[1 + (Z/1.35)²]}`,
//!   with the scaled distance `Z = R / W^(1/3)` in metres per cube root of kilograms of TNT
//!   (Kinney & Graham, *Explosive Shocks in Air*, 2nd ed., 1985). It is a fit for a burst in free
//!   air between `Z` of 0.05 and 40 m/kg^(1/3); beyond, it falls as `1/Z`, the spreading of an
//!   ordinary sound wave.
//! * **Arrival.** The shock front runs at `U = c₀·√(1 + (γ+1)/(2γ)·ΔP/P₀)` (Rankine–Hugoniot, for
//!   an ideal gas); the time to a distance is that speed integrated outward from the blast.
//! * **Effects.** Each effect is a published overpressure (windows, people, buildings); the distance
//!   is where the overpressure falls to it. The yield is a wide range, so each distance is too.
//!
//! The model gives *effects at a distance*; it contains nothing about making or improving an explosive.

use crate::atmosphere::P0;
use crate::atmosphere::speed_of_sound;
use crate::error::Result;
use crate::finding::Fact;
use crate::finding::Finding;
use crate::finding::FindingBuilder;
use crate::finding::Margin;
use crate::finding::Verdict;
use crate::geo::GeometryRole;
use crate::geo::marker;
use crate::geo::ring;
use crate::input::InputSpec;
use crate::input::Resolved;
use crate::input::Source;
use crate::instrument::Formula;
use crate::instrument::InstrumentId;
use crate::instrument::InstrumentSpec;
use crate::instruments::place_inputs;
use crate::instruments::wikipedia;
use crate::math::exp;
use crate::math::ln;
use crate::math::powf;
use crate::math::sqrt;
use crate::unit::Unit;

/// Energy of one kilogram of TNT, J/kg (the definition of "TNT equivalent").
pub const TNT_ENERGY: f64 = 4.184e6;
/// How much a burst on the ground acts like a larger charge in free air (the ground reflects the
/// blast). Recalled from the Kingery–Bulmash tables and not re-checked here; the wide range
/// 1.5 to 2.0 is used for the best case.
pub const SURFACE_FACTOR: f64 = 1.8;
/// The range of [`SURFACE_FACTOR`] used to widen the answer.
pub const SURFACE_FACTOR_RANGE: (f64, f64) = (1.5, 2.0);
/// Air's ratio of specific heats.
const GAMMA: f64 = 1.4;

/// A kind of propellant and the share of its mass that acts as TNT.
#[derive(Debug, Clone, Copy)]
pub struct Propellant {
	/// The code used for the `propellant_type` input.
	pub code: u8,
	/// Plain name.
	pub name: &'static str,
	/// Lowest, most likely and highest TNT-equivalent share of the propellant mass.
	pub yield_fraction: (f64, f64, f64),
	/// Where the figures come from, and what is an estimate.
	pub source: &'static str,
	/// Link.
	pub url: &'static str,
}

/// The propellants the instrument knows.
pub const PROPELLANTS: [Propellant; 3] = [
	Propellant {
		code: 1,
		name: "liquid oxygen and kerosene",
		yield_fraction: (0.01, 0.10, 0.20),
		source: "NASA-STD-8719.12A Table 5-29 gives liquid oxygen with RP-1 a TNT equivalence of 10% (and a second column of 20%); the lower end of 1% is the engine's own allowance for an accident in which little of it mixes (read from a search summary of the standard, not the table itself)",
		url: "https://standards.nasa.gov/system/files/tmp/nasa-std-871912a_with_change_2%20(1).pdf",
	},
	Propellant {
		code: 2,
		name: "liquid oxygen and methane",
		yield_fraction: (0.01, 0.10, 0.30),
		source: "Not in the NASA table. The engine takes the kerosene figures as the likely value and widens the top toward the hydrogen figure",
		url: "https://standards.nasa.gov/system/files/tmp/nasa-std-871912a_with_change_2%20(1).pdf",
	},
	Propellant {
		code: 3,
		name: "liquid oxygen and hydrogen",
		yield_fraction: (0.01, 0.14, 0.60),
		source: "NASA/TP-2016-219220: the standard recommends the larger of 8 W^(2/3) or 14% of the propellant weight, and static test stands were long assumed at 60% (read from a search summary); 1% is the engine's own allowance",
		url: "https://ntrs.nasa.gov/api/citations/20160006890/downloads/20160006890.pdf",
	},
];

/// An effect of overpressure, with the overpressure that causes it.
#[derive(Debug, Clone, Copy)]
pub struct Effect {
	/// A stable machine name.
	pub key: &'static str,
	/// What happens.
	pub label: &'static str,
	/// Lowest, most likely and highest overpressure that causes it, Pa.
	pub pascals: (f64, f64, f64),
	/// Where the figures come from.
	pub source: &'static str,
	/// Link.
	pub url: &'static str,
}

/// Overpressures at which things happen.
pub const EFFECTS: [Effect; 5] = [
	Effect {
		key: "windows_break",
		label: "windows begin to break",
		pascals: (1_000.0, 1_030.0, 6_900.0),
		source: "Typical window glass breaks at 0.15 to 0.22 psi (FEMA 428); the REMM table lists 0.15 to 1 psi; Wikipedia gives 1 psi for 'window glass shatters'. Taken as 1 kPa to 6.9 kPa",
		url: "https://remm.hhs.gov/PlanningGuidanceNuclearDetonation.pdf",
	},
	Effect {
		key: "windows_shatter",
		label: "window glass shatters and fragments can cause light injuries",
		pascals: (6_900.0, 6_900.0, 6_900.0),
		source: "Wikipedia, Overpressure: 1 psi (6.9 kPa), 'window glass shatters; light injuries from fragments occur'",
		url: "https://en.wikipedia.org/wiki/Overpressure",
	},
	Effect {
		key: "people_knocked_down",
		label: "people standing in the open are knocked down",
		pascals: (6_900.0, 21_000.0, 36_500.0),
		source: "No single clean figure was found. An explosion-safety table lists 1 psi (6.9 kPa) as 'person knocked down'; in a 1957 test a standing dummy was thrown at 5.3 psi (36.5 kPa). The range runs between them, with 3 psi as the engine's own middle (read from search summaries)",
		url: "https://en.wikipedia.org/wiki/Explosives_safety",
	},
	Effect {
		key: "eardrums_rupture",
		label: "eardrums begin to rupture (about 1% of people)",
		pascals: (34_500.0, 34_500.0, 34_500.0),
		source: "Wikipedia, Overpressure: 5 psi (34 kPa) ruptures eardrums in about 1% of subjects; most buildings other than reinforced concrete collapse at about the same pressure",
		url: "https://en.wikipedia.org/wiki/Overpressure",
	},
	Effect {
		key: "lungs_damaged",
		label: "the threshold for serious lung damage",
		pascals: (103_000.0, 103_000.0, 103_000.0),
		source: "Wikipedia, Overpressure: the threshold for lung damage is about 15 psi (103 kPa)",
		url: "https://en.wikipedia.org/wiki/Overpressure",
	},
];

pub(crate) fn spec() -> InstrumentSpec {
	let mut inputs = vec![
		InputSpec::setting("propellant_type", "Kind of propellant, if it is rocket propellant", Unit::Count, (0.0, 3.0), 0.0)
			.help("0 means the size is given directly as a mass of TNT below. 1 is liquid oxygen with kerosene, 2 liquid oxygen with methane, 3 liquid oxygen with hydrogen: then the size comes from the propellant mass and the share of it that acts as TNT."),
		InputSpec::setting("propellant_mass", "Mass of propellant", Unit::Kilogram, (0.0, 1.0e10), 0.0)
			.help("How much propellant was in the vehicle or tank that exploded. Only part of it ever acts as an explosive."),
		InputSpec::setting("yield_fraction", "Share of the propellant that acts as TNT", Unit::Fraction, (0.0, 1.0), 0.0)
			.help("Use 0 to take the published range for the propellant. A value you give replaces it, and the answer then has no spread from this."),
		InputSpec::setting("tnt_mass", "Size of the explosion as a mass of TNT", Unit::Kilogram, (0.0, 1.0e10), 1_000.0)
			.help("The explosion expressed as the mass of TNT that would release the same energy. A tonne of TNT releases about 4.2 billion joules. Used when no propellant kind is given."),
		InputSpec::setting("on_the_ground", "Burst on the ground", Unit::Flag, (0.0, 1.0), 1.0)
			.help("1 means the explosion happened on or near the ground, which reflects the blast and makes it act like a larger one; 0 means high in the air."),
		InputSpec::setting("distance", "Distance from the explosion", Unit::Metre, (1.0, 1.0e7), 1_000.0)
			.help("How far from the explosion the effects are worked out."),
		InputSpec::setting("claimed_window_distance", "Claimed distance at which windows broke", Unit::Metre, (0.0, 1.0e7), 0.0)
			.help("The farthest distance at which windows are said to have broken. Use 0 if no such claim is made."),
		InputSpec::setting("claimed_heard_distance", "Claimed distance it was heard from", Unit::Metre, (0.0, 1.0e7), 0.0)
			.help("The farthest distance at which the explosion is said to have been heard. Use 0 if no such claim is made."),
		InputSpec::setting("claimed_delay", "Claimed delay of the sound", Unit::Second, (0.0, 3.6e3), 0.0)
			.help("How long after seeing the explosion the shock or sound reached the distance above. Use 0 if no delay is claimed."),
		InputSpec::quantity("hearing_level", "Quietest push that counts as heard", Unit::Pascal, (2.0e-5, 1.0e3), (0.002, 0.02, 0.2))
			.help("How big the pressure change must be at the listener to be heard clearly: 0.02 Pa is about the level of ordinary conversation (60 decibels); a quiet room is far lower and a very loud noise far higher.")
			.source(Source::new("Sound pressure level: 0 dB is 20 micropascals, and 60 dB is 1000 times that", "https://en.wikipedia.org/wiki/Sound_pressure")),
		InputSpec::quantity("air_temperature", "Air temperature", Unit::Celsius, (200.0, 340.0), (268.15, 288.15, 303.15))
			.help("Warmer air carries the shock a little faster.")
			.source(Source::new("NPL, Speed of sound in air", "https://www.npl.co.uk/resources/q-a/speed-of-sound-in-air")),
		InputSpec::quantity("delay_timing_tolerance", "How exactly the delay was timed", Unit::Second, (0.0, 60.0), (0.1, 0.5, 2.0))
			.help("How far the claimed delay may be off because of how it was measured.")
			.source(Source::note("Typical error of a delay timed on video or by ear")),
		InputSpec::setting("bearing_to_observer", "Compass direction to the observer", Unit::Radian, (0.0, crate::math::TAU), 0.0)
			.help("Only used to place the observer on the globe: clockwise from north."),
	];
	inputs.extend(place_inputs(
		"explosion",
		"Where the explosion is",
		0.0,
		0.0,
	));
	InstrumentSpec {
		id: InstrumentId::BlastEffects,
		title: "What would the explosion do?".to_owned(),
		question: "An explosion of a given size goes off: how hard does the air push at a distance, how far away do windows break and people get knocked down, when does the shock arrive, and could it have been heard from there?".to_owned(),
		claim: "The windows said to have broken, the sound said to have been heard and the delay said to have been timed are what an explosion this size could cause.".to_owned(),
		inputs,
		limits: vec![
			"This estimates effects only, from published scaling of overpressure with distance; it says nothing about how an explosive is made or made stronger.".to_owned(),
			"Overpressure is a fit for a burst in free air, with a fixed boost for a burst on the ground; buildings, hills, water and the shape of the explosion change it, and sound near the ground is bent and absorbed over long distances.".to_owned(),
			"Far from the blast the fit simply spreads the sound out as the distance grows. Real air absorbs and bends sound, so it can be quieter than this far away (or, in a layer of air that traps sound, louder). A claim that something was heard far away is therefore judged generously: Breaks means it could not have been heard even then.".to_owned(),
			"Only part of rocket propellant explodes, and how much is poorly known after an accident: the yield is a wide range, and the answers carry it. A result of Can't tell means only the top of that range could do it.".to_owned(),
			"Windows and people differ: the pressures at which glass breaks and people fall are ranges taken from published tables, not sharp lines, and the effect of the pressure also depends on how long it lasts.".to_owned(),
			"Blast pressures are for the first, leading pulse; fires, fragments, ground shock and the pressure of a long-lasting burn are not modelled.".to_owned(),
		],
		formulas: vec![
			Formula::new("ΔP/P₀ = 808[1+(Z/4.5)²] / √{[1+(Z/0.048)²][1+(Z/0.32)²][1+(Z/1.35)²]},  Z = R/W^(1/3)", "Peak overpressure of a free-air TNT burst at scaled distance Z (Kinney–Graham)", Source::new("Kinney & Graham, Explosive Shocks in Air, 2nd ed., 1985 (as quoted in the arXiv paper 2408.04078 and MDPI Applied Sciences 12(5), 2691)", "https://arxiv.org/abs/2408.04078")),
			Formula::new("U = c₀·√(1 + (γ+1)/(2γ)·ΔP/P₀)", "Speed of a shock front (Rankine–Hugoniot, ideal gas)", wikipedia("Shock_wave")),
			Formula::new("W_TNT = share × propellant mass;  E = W × 4.184 MJ/kg", "TNT equivalent and energy of an explosion", wikipedia("TNT_equivalent")),
		],
	}
}

/// Peak overpressure over ambient pressure at scaled distance `z` (m/kg^(1/3)): the Kinney–Graham fit.
pub fn overpressure_ratio(z: f64) -> f64 {
	let a = 1.0 + (z / 0.048).powi(2);
	let b = 1.0 + (z / 0.32).powi(2);
	let c = 1.0 + (z / 1.35).powi(2);
	808.0 * (1.0 + (z / 4.5).powi(2)) / sqrt(a * b * c)
}

/// The scaled distance at which the overpressure ratio has fallen to `ratio`.
fn scaled_distance_for(ratio: f64) -> f64 {
	// The fit falls steadily with distance, so bisect in log space.
	let (mut lo, mut hi) = (ln(1.0e-3), ln(1.0e9));
	for _ in 0..120 {
		let mid = 0.5 * (lo + hi);
		if overpressure_ratio(exp(mid)) > ratio {
			lo = mid;
		} else {
			hi = mid;
		}
	}
	exp(0.5 * (lo + hi))
}

/// Time for the shock front to reach `radius` metres from a charge of `w` kilograms of TNT, s,
/// with ambient sound speed `c0`.
pub fn arrival_time(radius: f64, w: f64, c0: f64) -> f64 {
	let k = powf(w.max(1e-9), 1.0 / 3.0);
	let r_min = 0.05 * k;
	if radius <= r_min {
		return radius / (c0 * 5.0);
	}
	// Simpson's rule in ln r: t = ∫ r / U dln r.
	let n = 400;
	let (a, b) = (ln(r_min), ln(radius));
	let h = (b - a) / f64::from(n);
	let f = |u: f64| {
		let r = exp(u);
		let ratio = overpressure_ratio(r / k);
		r / (c0 * sqrt(1.0 + (GAMMA + 1.0) / (2.0 * GAMMA) * ratio))
	};
	let mut sum = f(a) + f(b);
	for i in 1..n {
		sum += f(a + h * f64::from(i)) * if i % 2 == 1 { 4.0 } else { 2.0 };
	}
	r_min / (c0 * 5.0) + sum * h / 3.0
}

#[allow(clippy::unnecessary_wraps)]
pub(crate) fn run(r: &Resolved, limits: &[String]) -> Result<Finding> {
	let kind = r.v("propellant_type").round();
	let p_mass = r.v("propellant_mass");
	let given_fraction = r.v("yield_fraction");
	let tnt_mass = r.v("tnt_mass");
	let ground = r.v("on_the_ground") >= 0.5;
	let distance = r.v("distance");
	let (claim_window, claim_heard, claim_delay) = (
		r.v("claimed_window_distance"),
		r.v("claimed_heard_distance"),
		r.v("claimed_delay"),
	);
	let hearing = r.v("hearing_level");
	let temperature = r.v("air_temperature");
	let timing = r.v("delay_timing_tolerance");
	let bearing = r.v("bearing_to_observer");
	let (lat, lon) = (r.v("explosion_latitude"), r.v("explosion_longitude"));
	let c0 = speed_of_sound(temperature);

	// The size as a range of TNT mass: (low, likely, high).
	let propellant = PROPELLANTS.iter().find(|p| f64::from(p.code) == kind);
	let (w_low, w, w_high) = match propellant {
		Some(p) if p_mass > 0.0 => {
			if given_fraction > 0.0 {
				let w = p_mass * given_fraction;
				(w, w, w)
			} else {
				let (lo, mid, hi) = p.yield_fraction;
				(p_mass * lo, p_mass * mid, p_mass * hi)
			}
		}
		_ => (tnt_mass, tnt_mass, tnt_mass),
	};
	let boost = |w: f64, f: f64| if ground { w * f } else { w };
	let w_eff = boost(w, SURFACE_FACTOR);
	let w_eff_low = boost(w_low, SURFACE_FACTOR_RANGE.0.min(SURFACE_FACTOR));
	let w_eff_high = boost(w_high, SURFACE_FACTOR_RANGE.1.max(SURFACE_FACTOR));
	let cube = |w: f64| powf(w.max(1e-9), 1.0 / 3.0);
	let overpressure_at = |w_e: f64, d: f64| P0 * overpressure_ratio(d / cube(w_e));
	let reach = |w_e: f64, pascals: f64| cube(w_e) * scaled_distance_for(pascals / P0);

	let sp = spec();
	let mut b = FindingBuilder::new(InstrumentId::BlastEffects, &sp.claim);
	let (p_here, p_low, p_high) = (
		overpressure_at(w_eff, distance),
		overpressure_at(w_eff_low, distance),
		overpressure_at(w_eff_high, distance),
	);
	b.fact(
		Fact::new(
			"tnt_equivalent_mass",
			"Size of the explosion as a mass of TNT",
			w,
			Unit::Kilogram,
		)
		.between(w_low, w_high),
	);
	b.fact(
		Fact::new(
			"energy",
			"Energy of the explosion",
			w * TNT_ENERGY,
			Unit::Joule,
		)
		.between(w_low * TNT_ENERGY, w_high * TNT_ENERGY),
	);
	b.fact(Fact::new(
		"scaled_distance",
		"Distance over the cube root of the TNT mass",
		distance / cube(w_eff),
		Unit::Ratio,
	));
	b.fact(
		Fact::new(
			"overpressure_at_distance",
			"Peak push of the air at the distance",
			p_here,
			Unit::KiloPascal,
		)
		.between(p_low, p_high),
	);
	b.fact(
		Fact::new(
			"arrival_time",
			"Time for the shock to reach the distance",
			arrival_time(distance, w_eff, c0),
			Unit::Second,
		)
		.between(
			arrival_time(distance, w_eff_high, c0),
			arrival_time(distance, w_eff_low, c0),
		),
	);
	b.fact(Fact::new(
		"speed_of_sound",
		"Speed of sound in this air",
		c0,
		Unit::MetrePerSecond,
	));

	let mut ring_data: Vec<(&'static str, f64)> = Vec::new();
	for e in &EFFECTS {
		let (lo_p, mid_p, hi_p) = e.pascals;
		let central = reach(w_eff, mid_p);
		// The farthest it reaches needs the biggest explosion and the weakest pressure that does it.
		let far = reach(w_eff_high, lo_p);
		let near = reach(w_eff_low, hi_p);
		b.fact(
			Fact::new(
				&format!("{}_distance", e.key),
				&format!("Distance at which {}", e.label),
				central,
				Unit::Metre,
			)
			.between(near.min(central), far.max(central)),
		);
		ring_data.push((e.label, central));
	}

	// Claims.
	let window_key = |f: &dyn Fn(&Effect) -> f64| f(&EFFECTS[0]);
	let _ = window_key;
	if claim_window > 0.0 {
		let (_, mid_p, lo_p) = (
			EFFECTS[0].pascals.2,
			EFFECTS[0].pascals.1,
			EFFECTS[0].pascals.0,
		);
		let central = reach(w_eff, mid_p);
		let farthest = reach(w_eff_high, lo_p);
		b.margin(
			Margin::new("Distance at which windows are claimed to break against the farthest this explosion could break them", claim_window, central, Unit::Kilometre)
				.with_best_case(claim_window * central / farthest.max(1e-9), Unit::Kilometre),
		);
	}
	if claim_heard > 0.0 {
		let pred = overpressure_at(w_eff, claim_heard);
		let pred_high = overpressure_at(w_eff_high, claim_heard);
		b.fact(
			Fact::new(
				"overpressure_at_heard_distance",
				"Push of the air at the distance it was heard from",
				pred,
				Unit::Pascal,
			)
			.between(overpressure_at(w_eff_low, claim_heard), pred_high),
		);
		b.margin(
			Margin::new(
				"Quietest push that counts as heard against the push at the distance it was said to be heard",
				hearing,
				pred,
				Unit::Pascal,
			)
			.with_best_case(hearing * pred / pred_high.max(1e-30), Unit::Pascal),
		);
	}
	if claim_delay > 0.0 {
		let t = arrival_time(distance, w_eff, c0);
		let allowance = timing + 0.03 * t;
		b.fact(Fact::new(
			"delay_gap",
			"Claimed delay minus the delay the shock needs",
			claim_delay - t,
			Unit::Second,
		));
		b.margin(Margin::new("Gap between the claimed delay and the delay the shock needs, against the allowance for timing and speed", (claim_delay - t).abs(), allowance, Unit::Second));
	}

	if let Some(p) = propellant.filter(|_| p_mass > 0.0) {
		b.assume(Some("propellant_type"), &format!("The propellant is {}; {} of the explosion's size comes from a share of its mass of {} to {} (most likely {}): {}.", p.name, Unit::Kilogram.show(w), crate::unit::pct(p.yield_fraction.0), crate::unit::pct(p.yield_fraction.2), crate::unit::pct(p.yield_fraction.1), p.source));
	} else {
		b.assume(
			Some("tnt_mass"),
			&format!(
				"The explosion is equivalent to {} of TNT.",
				Unit::Kilogram.show(tnt_mass)
			),
		);
	}
	b.assume(Some("on_the_ground"), if ground {
		"The burst is on the ground, so the ground reflects the blast and it acts like a charge 1.8 times larger (1.5 to 2.0 in the wide answer)."
	} else {
		"The burst is high in the air, so nothing reflects the blast."
	});
	b.assume(None, "Overpressure follows the Kinney–Graham fit for a free-air burst of TNT, and sound far away is spread out without absorption.");

	b.difficulty("Size", "The blast of an explosion falls off with the cube root of its size, so doubling the distance needs eight times the explosive to make the same push.", 1.0);
	b.difficulty("How much of the propellant exploded", "Rocket propellant is a fuel and an oxidiser that must mix before it explodes. Only part ever does, so the size of the explosion is a wide range, not one number.", (w_high / w_low.max(1e-9)).min(1.0e3).ln_1p());
	b.difficulty("Sound far away", "Far from a blast the push of the air is a faint sound wave. Air absorbs and bends it, and the model spreads it out without those effects.", 0.5);

	for (label, radius) in &ring_data {
		if *radius > 1.0 && *radius < 2.0e7 {
			b.geometry.rings.push(ring(
				GeometryRole::Blast,
				format!("Where {label}"),
				lat,
				lon,
				*radius,
				0.0,
			));
		}
	}
	b.geometry.points.push(marker(
		GeometryRole::Place,
		"The explosion",
		lat,
		lon,
		0.0,
		0.0,
	));
	let at = crate::geo::destination(lat, lon, bearing, distance);
	b.geometry.points.push(marker(
		GeometryRole::Place,
		"The observer",
		at.0,
		at.1,
		0.0,
		arrival_time(distance, w_eff, c0),
	));

	let windows = reach(w_eff, EFFECTS[0].pascals.1);
	let knocked = reach(w_eff, EFFECTS[2].pascals.1);
	let t_arrive = arrival_time(distance, w_eff, c0);
	let summary = move |verdict: Verdict, m: &[Margin]| {
		let core = format!(
			"An explosion equal to {} of TNT pushes the air at {} at {} and the shock arrives after {}; windows begin to break out to about {} and people in the open are knocked down within about {}",
			Unit::Kilogram.show(w),
			Unit::KiloPascal.show(p_here),
			Unit::Metre.show(distance),
			Unit::Second.show(t_arrive),
			Unit::Metre.show(windows),
			Unit::Metre.show(knocked),
		);
		match verdict {
			Verdict::CantTell if m.is_empty() => {
				format!("{core}. Nothing was claimed to compare against.")
			}
			Verdict::CantTell => {
				format!(
					"{core}. Only the top of the range of possible sizes could do what was claimed, so the model cannot say."
				)
			}
			Verdict::Holds => format!("{core}; the claim fits, with room to spare."),
			Verdict::Strained => format!("{core}; the claim fits only near the edge."),
			Verdict::Breaks => {
				format!(
					"{core}; the claim does not fit, even for the largest size in the range, because of: {}.",
					m.first()
						.map(|t| t.label.to_lowercase())
						.unwrap_or_default()
				)
			}
		}
	};
	Ok(b.finish(summary, limits, r))
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_fit_has_the_published_asymptotes() {
		// At Z = 1 m/kg^(1/3) the fit gives a ratio near 8 (about 800 kPa): Kinney and Graham's curve.
		let r = overpressure_ratio(1.0);
		assert!((6.0..12.0).contains(&r), "{r}");
		// Far away it falls as 1/Z with the coefficient 0.8274 worked out from the constants.
		let far = overpressure_ratio(1.0e4) * 1.0e4;
		assert!((far - 0.8274).abs() < 0.01, "{far}");
		// Strictly falling.
		let mut last = f64::MAX;
		for i in 0..200 {
			let v = overpressure_ratio(0.01 * 1.1_f64.powi(i));
			assert!(v < last);
			last = v;
		}
	}

	#[test]
	fn the_inverse_returns_the_distance() {
		for ratio in [1.0, 0.1, 0.01, 0.001] {
			let z = scaled_distance_for(ratio);
			assert!((overpressure_ratio(z) / ratio - 1.0).abs() < 1e-6);
		}
	}

	#[test]
	fn a_weak_shock_front_runs_at_the_speed_of_sound() {
		// Far from a charge the delay is distance over c0.
		let c0 = 340.0;
		let t = arrival_time(50_000.0, 1_000.0, c0);
		assert!((t / (50_000.0 / c0) - 1.0).abs() < 0.01, "{t}");
	}
}
