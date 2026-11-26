//! `sound.arrival`: when does a sound arrive, and how far away was it given the delay between
//! seeing and hearing it?
//!
//! # Formulas
//!
//! * Speed of sound in dry air `c = √(γ·R·T)` with γ = 1.4 and R = 287.05 J/(kg·K)
//!   (343.2 m/s at 20 °C; NPL, "Speed of sound in air").
//! * Wind blowing along the path from the source to the listener adds to `c`.
//! * Delay `t = d / c_eff`; implied distance `d = t · c_eff`. Light is treated as
//!   instantaneous (it crosses 300 km in a thousandth of a second).
//! * With the speed of sound known only to a fraction `u`, the delay over a distance lies between
//!   `d / (c_eff·(1 + u))` and `d / (c_eff·(1 − u))`. That range is not symmetrical about `t`, so a
//!   reported delay is judged against the room its own side of `t` has, and the same two ends
//!   give the nearest and farthest distance the delay allows.

use crate::atmosphere::speed_of_sound;
use crate::error::EngineError;
use crate::error::Result;
use crate::finding::Fact;
use crate::finding::Finding;
use crate::finding::FindingBuilder;
use crate::finding::Margin;
use crate::finding::STRAINED_FROM;
use crate::finding::Verdict;
use crate::geo::GeometryRole;
use crate::geo::destination;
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
use crate::unit::Unit;

pub(crate) fn spec() -> InstrumentSpec {
	let npl = || {
		Source::new(
			"NPL, Speed of sound in air",
			"https://www.npl.co.uk/resources/q-a/speed-of-sound-in-air",
		)
	};
	let mut inputs = vec![
		InputSpec::setting("distance", "Distance between the sound and the listener", Unit::Kilometre, (0.0, 1.0e6), 3_000.0)
			.help("How far away the thing that made the sound is claimed to be. Use 0 if only the delay is known."),
		InputSpec::setting("delay", "Delay between seeing and hearing", Unit::Second, (0.0, 3600.0), 8.7)
			.help("The time between seeing an event (a flash, a puff of smoke) and hearing it. Light is so fast that it arrives at once, so this is the time the sound took. Use 0 if only the distance is known."),
		InputSpec::quantity("air_temperature", "Air temperature", Unit::Celsius, (200.0, 340.0), (268.15, 288.15, 303.15))
			.help("Sound travels faster in warmer air: about 0.6 m/s more for each degree Celsius.")
			.source(npl()),
		InputSpec::quantity("wind_along_path", "Wind along the path", Unit::MetrePerSecond, (-100.0, 100.0), (-5.0, 0.0, 5.0))
			.help("Wind component blowing from the source toward the listener (positive speeds the sound up, negative slows it). Sound is carried by moving air.")
			.source(Source::note("Typical surface winds")),
		InputSpec::quantity("delay_timing_tolerance", "How exactly the delay was timed", Unit::Second, (0.0, 60.0), (0.03, 0.1, 0.3))
			.help("How far the delay may be off because of how it was measured: a video frame is about 0.03 s, and picking the exact moment of a bang from a recording or memory is much less exact.")
			.source(Source::note("30 fps video frame is 0.033 s")),
		InputSpec::quantity("speed_uncertainty", "How well the speed of sound is known", Unit::Fraction, (0.0, 0.5), (0.01, 0.03, 0.06))
			.help("Air layers of different temperature and humidity change the speed of sound along the path. This is the fraction by which the real average speed may differ from the one computed.")
			.source(Source::note("Engine's own allowance for humidity and temperature layers")),
		InputSpec::setting("bearing_to_source", "Compass direction to the sound", Unit::Radian, (0.0, crate::math::TAU), 0.0)
			.help("Only used to place the source on the globe: clockwise from north."),
	];
	inputs.extend(place_inputs("observer", "Listener", 0.0, 0.0));
	InstrumentSpec {
		id: InstrumentId::SoundArrival,
		title: "When does the sound arrive?".to_owned(),
		question: "How long does a sound take to cover a distance, and how far away was something if the sound arrived a given time after the sight of it?".to_owned(),
		claim: "The delay between seeing and hearing the event matches the distance, to within how well the delay was timed and how well the speed of sound is known.".to_owned(),
		inputs,
		limits: vec![
			"Sound is taken to travel in a straight line at one average speed; real sound bends in layered air and in wind that changes with height.".to_owned(),
			"Very loud sounds (shock waves) travel faster than ordinary sound near their source; this is ignored.".to_owned(),
			"Terrain and buildings, which can block or echo sound, are ignored.".to_owned(),
			"Moving sources, such as a rocket flying away while it is heard, are not modelled: the source is treated as fixed.".to_owned(),
			"Humidity changes the speed of sound by well under 1% and is folded into the speed uncertainty.".to_owned(),
		],
		formulas: vec![
			Formula::new("c = √(γ·R·T)", "Speed of sound in dry air", wikipedia("Speed_of_sound")),
			Formula::new("t = d / (c + w)", "Delay over a distance d with wind w along the path", wikipedia("Speed_of_sound")),
		],
	}
}

/// Every value of `distance` or `delay` at which the verdict can change, solved exactly.
///
/// The verdict is one comparison: the gap between the reported delay and the delay sound needs,
/// against an allowance, with a different allowance on the early and late sides (see [`run`]). With
/// `c` the speed along the path, `t` the reported delay, `a` the timing allowance and `u` the
/// speed uncertainty, the verdict changes where the gap is the fraction `k` of the allowance, for `k`
/// equal to [`STRAINED_FROM`] and to 1:
///
/// * on the late side (`t ≥ d/c`): `d = c·(t − k·a) / (1 + k·u/(1−u))`;
/// * on the early side (`t ≤ d/c`): `d = c·(t + k·a) / (1 − k·u/(1+u))`.
///
/// Varying the delay at a fixed distance gives `t = d/c ± k·(a + (d/c)·u/(1∓u))`. The check also
/// stops existing when the distance or delay is zero. Returns `None` for any other input.
pub(crate) fn change_points(
	key: &str,
	v: &std::collections::BTreeMap<String, f64>,
) -> Option<Vec<f64>> {
	let get = |k: &str| v.get(k).copied();
	let c = speed_of_sound(get("air_temperature")?) + get("wind_along_path")?;
	let (dist, delay) = (get("distance")?, get("delay")?);
	let (a, u) = (get("delay_timing_tolerance")?, get("speed_uncertainty")?);
	if c <= 1.0 || u >= 1.0 {
		return None;
	}
	let ks = [STRAINED_FROM, 1.0];
	let mut out = vec![0.0];
	match key {
		"distance" if delay > 0.0 => {
			for k in ks {
				out.push(c * (delay - k * a) / (1.0 + k * u / (1.0 - u)));
				out.push(c * (delay + k * a) / (1.0 - k * u / (1.0 + u)));
			}
			out.push(c * delay);
		}
		"delay" if dist > 0.0 => {
			let t0 = dist / c;
			for k in ks {
				out.push(t0 + k * (a + t0 * u / (1.0 - u)));
				out.push(t0 - k * (a + t0 * u / (1.0 + u)));
			}
			out.push(t0);
		}
		_ => return None,
	}
	Some(out)
}

pub(crate) fn run(r: &Resolved, limits: &[String]) -> Result<Finding> {
	let dist = r.v("distance");
	let delay = r.v("delay");
	let temp = r.v("air_temperature");
	let wind = r.v("wind_along_path");
	let tol_t = r.v("delay_timing_tolerance");
	let tol_c = r.v("speed_uncertainty");
	let (lat, lon) = (r.v("observer_latitude"), r.v("observer_longitude"));
	let bearing = r.v("bearing_to_source");
	if dist <= 0.0 && delay <= 0.0 {
		return Err(EngineError::inconsistent(
			"give a distance, a delay, or both",
		));
	}
	let c = speed_of_sound(temp);
	let c_eff = c + wind;
	if c_eff <= 1.0 {
		return Err(EngineError::inconsistent(
			"the wind against the sound is as fast as sound itself, so it would not arrive",
		));
	}
	let sp = spec();
	let mut b = FindingBuilder::new(InstrumentId::SoundArrival, &sp.claim);
	b.fact(Fact::new(
		"speed_of_sound",
		"Speed of sound at this temperature",
		c,
		Unit::MetrePerSecond,
	));
	b.fact(Fact::new(
		"effective_speed",
		"Speed of sound along the path, with wind",
		c_eff,
		Unit::MetrePerSecond,
	));

	let expected_delay = if dist > 0.0 { Some(dist / c_eff) } else { None };
	let implied_distance = if delay > 0.0 {
		Some(delay * c_eff)
	} else {
		None
	};
	if let Some(t) = expected_delay {
		b.fact(
			Fact::new(
				"expected_delay",
				"Delay the sound needs over the claimed distance",
				t,
				Unit::Second,
			)
			.between(
				dist / (c_eff * (1.0 + tol_c)),
				dist / (c_eff * (1.0 - tol_c)),
			),
		);
	}
	// The nearest and farthest distances the reported delay allows: the delay itself is known to
	// within tol_t, and sound may be that much slower or faster.
	let allowed = implied_distance.map(|d| {
		(
			(d - tol_t * c_eff).max(0.0) * (1.0 - tol_c),
			(d + tol_t * c_eff) * (1.0 + tol_c),
		)
	});
	if let (Some(d), Some((near, far))) = (implied_distance, allowed) {
		b.fact(
			Fact::new(
				"implied_distance",
				"Distance implied by the delay",
				d,
				Unit::Kilometre,
			)
			.between(near, far),
		);
	}
	// The allowance is not the same on both sides of the delay sound needs. Sound tol_c slower
	// takes t / (1 − tol_c), but sound tol_c faster only shortens the delay to t / (1 + tol_c):
	// the late side has t·tol_c / (1 − tol_c) of room and the early side t·tol_c / (1 + tol_c).
	// One allowance of t·tol_c on both sides, as before, let a delay outside the interval in and
	// kept one inside it out.
	let compared = expected_delay.filter(|_| delay > 0.0);
	// The allowance, for the margin and to weigh the difficulties. With nothing to compare, it
	// only weighs the difficulties, as a single figure.
	let allowance = match compared {
		Some(t) if delay >= t => tol_t + t * tol_c / (1.0 - tol_c),
		Some(t) => tol_t + t * tol_c / (1.0 + tol_c),
		None => {
			tol_t
				+ tol_c
					* expected_delay
						.or(delay.gt(&0.0).then_some(delay))
						.unwrap_or(0.0)
		}
	};
	if let Some(t) = compared {
		b.margin(Margin::new("Gap between the reported delay and the delay sound needs, against the allowance for timing and speed", (delay - t).abs(), allowance, Unit::Second));
		b.fact(Fact::new(
			"delay_gap",
			"Reported delay minus the delay sound needs",
			delay - t,
			Unit::Second,
		));
		b.fact(Fact::new(
			"allowance",
			"Allowance for timing error and speed uncertainty",
			allowance,
			Unit::Second,
		));
	}
	b.assume(
		Some("air_temperature"),
		&format!(
			"Sound travels at {} in dry air at {}.",
			Unit::MetrePerSecond.show(c),
			Unit::Celsius.show(temp)
		),
	);
	b.assume(
		Some("wind_along_path"),
		&format!(
			"A wind of {} blows along the path from source to listener.",
			Unit::MetrePerSecond.show(wind)
		),
	);
	b.assume(
		None,
		"Light arrives instantly, so the delay is the sound's travel time.",
	);

	b.difficulty(
		"Sound is slow",
		"Sound covers about a kilometre every three seconds, so any gap between seeing and hearing is large enough to measure, which is what makes it useful for estimating distance.",
		0.3,
	);
	b.difficulty(
		"Timing the delay",
		"The delay has to be read from video frames or memory. One video frame at 30 per second is a thirtieth of a second, or about 11 metres of distance.",
		tol_t / allowance.max(1e-9),
	);
	b.difficulty(
		"Air that is not the same everywhere",
		"Temperature and wind change with height and along the path, so the average speed of sound is only known to a few percent.",
		(allowance - tol_t).max(0.0) / allowance.max(1e-9),
	);

	let radius = implied_distance
		.or((dist > 0.0).then_some(dist))
		.unwrap_or(0.0);
	if let Some(d) = implied_distance {
		b.geometry.rings.push(ring(
			GeometryRole::SoundFront,
			"Where the sound could have come from, from the delay",
			lat,
			lon,
			d,
			0.0,
		));
		if let Some((near, far)) = allowed {
			b.geometry.rings.push(ring(
				GeometryRole::SoundFront,
				"Nearest the delay allows",
				lat,
				lon,
				near,
				0.0,
			));
			b.geometry.rings.push(ring(
				GeometryRole::SoundFront,
				"Farthest the delay allows",
				lat,
				lon,
				far,
				0.0,
			));
		}
	}
	if dist > 0.0 {
		if implied_distance.is_none() {
			b.geometry.rings.push(ring(
				GeometryRole::SoundFront,
				"Claimed distance",
				lat,
				lon,
				dist,
				0.0,
			));
		}
		let at = destination(lat, lon, bearing, dist);
		b.geometry.points.push(marker(
			GeometryRole::Place,
			"Source at the claimed distance",
			at.0,
			at.1,
			0.0,
			0.0,
		));
	}
	b.geometry
		.points
		.push(marker(GeometryRole::Place, "Listener", lat, lon, 0.0, 0.0));
	let _ = radius;

	let summary = move |verdict: Verdict, _m: &[Margin]| {
		match (expected_delay, implied_distance) {
			(Some(t), Some(d)) => {
				match verdict {
					Verdict::Holds | Verdict::Strained => {
						format!(
							"A delay of {} fits a distance of {}: sound needs {} to cover it, and the difference of {} is within the {} allowed.{}",
							Unit::Second.show(delay),
							Unit::Kilometre.show(dist),
							Unit::Second.show(t),
							Unit::Second.show((delay - t).abs()),
							Unit::Second.show(allowance),
							if verdict == Verdict::Strained {
								" It uses most of the allowance, so a little more error would break it."
							} else {
								""
							}
						)
					}
					_ => {
						format!(
							"A delay of {} implies about {} away, but the claim says {}: sound would need {} to cover that, a gap of {} against an allowance of {}.",
							Unit::Second.show(delay),
							Unit::Kilometre.show(d),
							Unit::Kilometre.show(dist),
							Unit::Second.show(t),
							Unit::Second.show((delay - t).abs()),
							Unit::Second.show(allowance),
						)
					}
				}
			}
			(Some(t), None) => {
				format!(
					"Sound would take about {} to cover {} at {}. No delay was reported to compare against.",
					Unit::Second.show(t),
					Unit::Kilometre.show(dist),
					Unit::MetrePerSecond.show(c_eff)
				)
			}
			(None, Some(d)) => {
				format!(
					"A delay of {} means the sound travelled about {} at {}. No distance was claimed to compare against.",
					Unit::Second.show(delay),
					Unit::Kilometre.show(d),
					Unit::MetrePerSecond.show(c_eff)
				)
			}
			(None, None) => String::new(),
		}
	};
	Ok(b.finish(summary, limits, r))
}
