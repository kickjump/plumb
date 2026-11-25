//! `fall.ballistic`: something falling or thrown through air. How long does it take, how fast
//! does it get, and how far could it land?
//!
//! # Model
//!
//! A point mass moves in one vertical plane over a round Earth, under gravity `μ/(R+h)²` and a
//! drag force `½·ρ·|v−w|²·Cd·A` against the air's motion relative to it, with the density of the
//! 1976 U.S. Standard Atmosphere ([`crate::atmosphere`]). A steady horizontal wind `w` blows along
//! the path. It is integrated with fourth-order Runge–Kutta ([`crate::math::rk4`]).
//!
//! Everything turns on one number, the *ballistic coefficient* `β = m / (Cd·A)`: a heavy, compact
//! object has a large one and falls almost as if there were no air; a light, wide one has a small
//! one and drifts down at its terminal speed `v_t = √(2·m·g / (ρ·Cd·A))`. The coefficient of a real object is
//! rarely known better than a few tens of percent, so every claim is judged against a bracket:
//! the same fall flown with `β` a given fraction larger and smaller.
//!
//! * A claimed **fall time** must be no shorter than the quickest fall in the bracket and no
//!   longer than the slowest.
//! * A claimed **peak speed** or **impact speed** likewise.
//! * A claimed **range** must be no more than the farthest the thing could land: the largest
//!   range in the bracket, at the best launch angle if the angle is searched.
//!
//! Source for the equations of motion: Zipfel, *Modeling and Simulation of Aerospace Vehicle
//! Dynamics*, ch. 3; terminal speed: Wikipedia, "Terminal velocity".

use crate::atmosphere::at_altitude;
use crate::error::EngineError;
use crate::error::Result;
use crate::finding::Fact;
use crate::finding::Finding;
use crate::finding::FindingBuilder;
use crate::finding::Margin;
use crate::finding::Verdict;
use crate::geo::GeoPoint;
use crate::geo::GeometryRole;
use crate::geo::Path;
use crate::geo::destination;
use crate::geo::marker;
use crate::geo::ring;
use crate::geo::thin;
use crate::input::InputSpec;
use crate::input::Resolved;
use crate::input::Source;
use crate::instrument::Formula;
use crate::instrument::InstrumentId;
use crate::instrument::InstrumentSpec;
use crate::instruments::place_inputs;
use crate::instruments::wikipedia;
use crate::math::MU_EARTH;
use crate::math::PI;
use crate::math::R_EARTH;
use crate::math::cos;
use crate::math::rk4;
use crate::math::sin;
use crate::math::sqrt;
use crate::unit::Unit;

/// Longest fall followed, s. A fall from the edge of space takes about a quarter of an hour; a very light object can drift for longer.
const MAX_TIME: f64 = 3_600.0;
/// Launch angles tried when the angle is searched, rad: from slightly downward to straight up.
const ANGLE_STEPS: u32 = 36;

pub(crate) fn spec() -> InstrumentSpec {
	let example = || {
		Source::note(
			"Example values for a piece of debris; replace them with the object in question",
		)
	};
	let mut inputs = vec![
		InputSpec::setting("release_height", "Height it starts from", Unit::Metre, (0.0, 4.0e5), 1_000.0)
			.help("How high above sea level the object is when it starts to fall or is thrown."),
		InputSpec::setting("release_speed", "Speed at the start", Unit::MetrePerSecond, (0.0, 4.0e3), 0.0)
			.help("How fast it is moving when it starts, in the direction below. Zero means it is simply dropped."),
		InputSpec::setting("release_angle", "Direction at the start", Unit::Radian, (-core::f64::consts::FRAC_PI_2, core::f64::consts::FRAC_PI_2), -core::f64::consts::FRAC_PI_2)
			.help("The angle of the start direction above the horizon: 90° is straight up, 0° level, −90° straight down (the default, for something dropped)."),
		InputSpec::setting("angle_search", "Try every launch angle for the range", Unit::Flag, (0.0, 1.0), 0.0)
			.help("1 means the farthest possible landing is found by trying launch angles from slightly below the horizon to straight up; 0 means only the direction given above is used."),
		InputSpec::quantity("mass", "Mass of the object", Unit::Kilogram, (1.0e-4, 1.0e7), (5.0, 10.0, 20.0))
			.help("How much the object weighs. With its size and shape, it decides how well it cuts through the air.")
			.source(example()),
		InputSpec::quantity("frontal_area", "Area it presents to the air", Unit::SquareMetre, (1.0e-5, 1.0e4), (0.05, 0.1, 0.2))
			.help("The area of its shadow seen from the direction it is moving.")
			.source(example()),
		InputSpec::quantity("drag_coefficient", "How much the air resists it", Unit::Ratio, (0.05, 3.0), (0.8, 1.0, 1.3))
			.help("The drag coefficient: a number for how streamlined the shape is. About 0.05 for a smooth teardrop, 0.5 for a sphere, 1 to 1.3 for a flat plate or a tumbling person, 1.5 for an open parachute canopy.")
			.source(wikipedia("Drag_coefficient")),
		InputSpec::quantity("ballistic_uncertainty", "How well its drag is known", Unit::Fraction, (0.0, 3.0), (0.1, 0.3, 0.6))
			.help("The fraction by which the object's ballistic coefficient (mass over drag area) may be off, for example because it tumbles or its shape is unknown. Every claim is judged against a fall with the coefficient this much larger and this much smaller.")
			.source(Source::note("Engine's own allowance; tumbling or shapeless debris can differ more")),
		InputSpec::quantity("wind_along_path", "Wind along the path", Unit::MetrePerSecond, (-100.0, 100.0), (-5.0, 0.0, 5.0))
			.help("A steady horizontal wind in the direction of travel (positive carries the object farther). Real wind changes with height; this is one average.")
			.source(Source::note("Typical surface winds")),
		InputSpec::setting("end_height", "Height the fall is followed down to", Unit::Metre, (0.0, 4.0e5), 0.0)
			.help("The fall ends at this height above sea level: the ground, or the height at which a parachute opened."),
		InputSpec::quantity("claim_tolerance", "How exactly the claimed numbers were measured", Unit::Fraction, (0.0, 0.5), (0.0, 0.02, 0.1))
			.help("The fraction by which each claimed number may be off (a stopwatch, a speed read from a screen).")
			.source(Source::note("Typical error of a timed or read-off number")),
		InputSpec::setting("claimed_fall_time", "Claimed time of the fall", Unit::Second, (0.0, MAX_TIME), 0.0)
			.help("How long the fall is said to have taken, from the start to the end height. Use 0 if no time is claimed."),
		InputSpec::setting("claimed_peak_speed", "Claimed fastest speed", Unit::MetrePerSecond, (0.0, 1.0e4), 0.0)
			.help("The highest speed the object is said to have reached during the fall. Use 0 if none is claimed."),
		InputSpec::setting("claimed_impact_speed", "Claimed speed at the end", Unit::MetrePerSecond, (0.0, 1.0e4), 0.0)
			.help("The speed the object is said to have had at the end height. Use 0 if none is claimed."),
		InputSpec::setting("claimed_range", "Claimed distance along the ground", Unit::Metre, (0.0, 1.0e7), 0.0)
			.help("How far from the start, along the ground, the object is said to have landed. Use 0 if none is claimed."),
		InputSpec::setting("bearing", "Compass direction of travel", Unit::Radian, (0.0, crate::math::TAU), 0.0)
			.help("Only used to place the path on the globe: clockwise from north."),
	];
	inputs.extend(place_inputs("release", "Where it starts", 0.0, 0.0));
	InstrumentSpec {
		id: InstrumentId::FallBallistic,
		title: "How long would it fall?".to_owned(),
		question: "Something falls or is thrown through the air from a given height and speed: how long does it take, how fast does it get, how far can it land, and does that fit what was claimed?".to_owned(),
		claim: "The claimed time, speed and distance of the fall are possible for an object of this mass, size and shape.".to_owned(),
		inputs,
		limits: vec![
			"The object is a point with a single drag coefficient; tumbling, spinning, lift, parachutes opening part-way and breaking up are not modelled.".to_owned(),
			"Wind is one steady horizontal value; real wind changes with height and can carry light objects far from where this model puts them.".to_owned(),
			"The ground is flat at sea level and the Earth's spin and the Coriolis effect are ignored, which matters only for falls of many kilometres.".to_owned(),
			"Drag is judged against a bracket on the ballistic coefficient. A verdict of Breaks means no object whose coefficient lies in the bracket could do what was claimed, not that no object could.".to_owned(),
			"Hypersonic heating, which would burn up or break up an object falling faster than a few kilometres per second, is not modelled (see reentry.heating).".to_owned(),
		],
		formulas: vec![
			Formula::new("m·dv/dt = −m·g·r̂ − ½·ρ·|v−w|·(v−w)·Cd·A", "Motion of a falling or thrown object", wikipedia("Equations_for_a_falling_body")),
			Formula::new("v_t = √(2·m·g / (ρ·Cd·A))", "Terminal speed: where drag balances weight", wikipedia("Terminal_velocity")),
			Formula::new("β = m / (Cd·A)", "Ballistic coefficient", wikipedia("Ballistic_coefficient")),
		],
	}
}

/// The state of one flight: horizontal distance, height, horizontal speed, vertical speed.
type S = [f64; 4];

/// What one simulated fall produced.
struct Fall {
	time: f64,
	range: f64,
	impact_speed: f64,
	peak_speed: f64,
	peak_speed_height: f64,
	apex: f64,
	path: Vec<(f64, f64, f64)>,
	/// Whether the object reached the end height within [`MAX_TIME`].
	finished: bool,
}

/// Everything one flight needs.
struct Body {
	mass: f64,
	/// Drag coefficient times area, m², after any ballistic-coefficient adjustment.
	cda: f64,
	wind: f64,
}

fn deriv(b: &Body, y: &S) -> S {
	let h = y[1];
	let g = MU_EARTH / ((R_EARTH + h) * (R_EARTH + h));
	let air = at_altitude(h);
	let (rx, rz) = (y[2] - b.wind, y[3]);
	let v = sqrt(rx * rx + rz * rz);
	let k = 0.5 * air.density * v * b.cda / b.mass;
	[y[2], y[3], -k * rx, -g - k * rz]
}

fn fly(b: &Body, h0: f64, v0: f64, angle: f64, end_height: f64, record: bool) -> Fall {
	let mut y: S = [0.0, h0, v0 * cos(angle), v0 * sin(angle)];
	let mut t = 0.0;
	let mut peak = (v0, h0);
	let mut apex = h0;
	let mut path = Vec::new();
	if record {
		path.push((t, y[0], y[1]));
	}
	let mut last_record = 0.0;
	let mut finished = false;
	while t < MAX_TIME {
		// Fine steps near the ground where the air is thick, coarse in thin air.
		let dt = if y[1] > 120_000.0 {
			1.0
		} else {
			0.05 + 0.2 * (y[1] / 20_000.0).clamp(0.0, 1.0)
		};
		let next = rk4::<4>(&y, t, dt, &|_, s| deriv(b, s));
		t += dt;
		let speed = sqrt(next[2] * next[2] + next[3] * next[3]);
		if speed > peak.0 {
			peak = (speed, next[1]);
		}
		apex = apex.max(next[1]);
		if next[1] <= end_height && next[3] < 0.0 {
			// Interpolate to the end height inside the step.
			let f = ((y[1] - end_height) / (y[1] - next[1]).max(1e-12)).clamp(0.0, 1.0);
			let mut end = y;
			for i in 0..4 {
				end[i] += (next[i] - y[i]) * f;
			}
			let t_end = t - dt + dt * f;
			if record {
				path.push((t_end, end[0], end[1]));
			}
			return Fall {
				time: t_end,
				range: end[0],
				impact_speed: sqrt(end[2] * end[2] + end[3] * end[3]),
				peak_speed: peak.0,
				peak_speed_height: peak.1,
				apex,
				path,
				finished: true,
			};
		}
		y = next;
		if record && t - last_record >= 0.5 {
			path.push((t, y[0], y[1]));
			last_record = t;
		}
	}
	let _ = &mut finished;
	Fall {
		time: t,
		range: y[0],
		impact_speed: sqrt(y[2] * y[2] + y[3] * y[3]),
		peak_speed: peak.0,
		peak_speed_height: peak.1,
		apex,
		path,
		finished,
	}
}

/// The largest range over launch angles from slightly below the horizon to straight up.
fn best_range(b: &Body, h0: f64, v0: f64, end_height: f64) -> (f64, f64) {
	let (lo, hi) = (-0.15_f64, core::f64::consts::FRAC_PI_2);
	let mut best = (f64::MIN, lo);
	for i in 0..=ANGLE_STEPS {
		let a = lo + (hi - lo) * f64::from(i) / f64::from(ANGLE_STEPS);
		let r = fly(b, h0, v0, a, end_height, false).range;
		if r > best.0 {
			best = (r, a);
		}
	}
	best
}

pub(crate) fn run(r: &Resolved, limits: &[String]) -> Result<Finding> {
	let (h0, v0, angle) = (
		r.v("release_height"),
		r.v("release_speed"),
		r.v("release_angle"),
	);
	let end_h = r.v("end_height");
	let mass = r.v("mass");
	let area = r.v("frontal_area");
	let cd = r.v("drag_coefficient");
	let uncertainty = r.v("ballistic_uncertainty");
	let wind = r.v("wind_along_path");
	let tol = r.v("claim_tolerance");
	let search = r.v("angle_search") >= 0.5;
	let (claim_t, claim_peak, claim_end, claim_range) = (
		r.v("claimed_fall_time"),
		r.v("claimed_peak_speed"),
		r.v("claimed_impact_speed"),
		r.v("claimed_range"),
	);
	let bearing = r.v("bearing");
	let (lat, lon) = (r.v("release_latitude"), r.v("release_longitude"));
	if end_h >= h0 && v0 <= 0.0 {
		return Err(EngineError::inconsistent(
			"the fall ends at or above where it starts, and there is no speed to carry it up",
		));
	}
	let cda = cd * area;
	let body = |factor: f64| {
		Body {
			mass,
			cda: cda * factor,
			wind,
		}
	};
	// A larger ballistic coefficient is a smaller drag area for the same mass.
	let fast = body(1.0 / (1.0 + uncertainty));
	let slow = body(1.0 + uncertainty);
	let usual = body(1.0);
	let central = fly(&usual, h0, v0, angle, end_h, true);
	let quick = fly(&fast, h0, v0, angle, end_h, false);
	let slowest = fly(&slow, h0, v0, angle, end_h, false);
	if !central.finished {
		return Err(EngineError::inconsistent(
			"the object does not come down to the end height within an hour: it is thrown too fast or too high for this model",
		));
	}
	let reach = if search {
		best_range(&fast, h0, v0, end_h)
	} else {
		(quick.range, angle)
	};
	let g_end = MU_EARTH / ((R_EARTH + end_h) * (R_EARTH + end_h));
	let terminal = |h: f64| {
		let rho = at_altitude(h).density.max(1e-12);
		let g = MU_EARTH / ((R_EARTH + h) * (R_EARTH + h));
		sqrt(2.0 * mass * g / (rho * cda))
	};

	let sp = spec();
	let mut b = FindingBuilder::new(InstrumentId::FallBallistic, &sp.claim);
	let span = |lo: f64, hi: f64| (lo.min(hi), lo.max(hi));
	let (t_lo, t_hi) = span(quick.time, slowest.time);
	let (p_lo, p_hi) = span(quick.peak_speed, slowest.peak_speed);
	let (i_lo, i_hi) = span(quick.impact_speed, slowest.impact_speed);
	b.fact(
		Fact::new(
			"fall_time",
			"Time to fall to the end height",
			central.time,
			Unit::Second,
		)
		.between(t_lo, t_hi),
	);
	b.fact(
		Fact::new(
			"peak_speed",
			"Fastest speed on the way",
			central.peak_speed,
			Unit::MetrePerSecond,
		)
		.between(p_lo, p_hi),
	);
	b.fact(Fact::new(
		"peak_speed_height",
		"Height of the fastest speed",
		central.peak_speed_height,
		Unit::Kilometre,
	));
	b.fact(
		Fact::new(
			"impact_speed",
			"Speed at the end height",
			central.impact_speed,
			Unit::MetrePerSecond,
		)
		.between(i_lo, i_hi),
	);
	b.fact(Fact::new(
		"terminal_speed_at_end",
		"Terminal speed in the air at the end height",
		terminal(end_h),
		Unit::MetrePerSecond,
	));
	b.fact(Fact::new(
		"terminal_speed_at_start",
		"Terminal speed in the air at the start height",
		terminal(h0),
		Unit::MetrePerSecond,
	));
	b.fact(
		Fact::new(
			"distance_travelled",
			"Distance along the ground from the start",
			central.range,
			Unit::Metre,
		)
		.between(
			quick.range.min(slowest.range),
			quick.range.max(slowest.range),
		),
	);
	b.fact(Fact::new(
		"highest_point",
		"Highest point reached",
		central.apex,
		Unit::Kilometre,
	));
	b.fact(Fact::new(
		"farthest_landing",
		"Farthest it could land (best case for the drag)",
		reach.0,
		Unit::Metre,
	));
	b.fact(Fact::new(
		"farthest_landing_angle",
		"Launch angle of that farthest landing",
		reach.1,
		Unit::Radian,
	));
	b.fact(Fact::new(
		"ballistic_coefficient",
		"Mass over drag area",
		mass / cda,
		Unit::Ratio,
	));
	b.fact(Fact::new(
		"free_fall_time_without_air",
		"Time the same fall would take with no air",
		free_fall_time(h0, end_h, v0, angle, g_end),
		Unit::Second,
	));

	// Claims. Each is compared with the bracket, widened by the measurement tolerance.
	if claim_t > 0.0 {
		b.margin(Margin::new(
			"Time claimed against the quickest the object could fall",
			t_lo,
			claim_t * (1.0 + tol),
			Unit::Second,
		));
		b.margin(Margin::new(
			"Time claimed against the slowest the object could fall",
			claim_t * (1.0 - tol),
			t_hi,
			Unit::Second,
		));
	}
	if claim_peak > 0.0 {
		b.margin(Margin::new(
			"Peak speed claimed against the fastest the object could reach",
			claim_peak * (1.0 - tol),
			p_hi,
			Unit::MetrePerSecond,
		));
		b.margin(Margin::new(
			"Peak speed claimed against the slowest peak the object could have",
			p_lo,
			claim_peak * (1.0 + tol),
			Unit::MetrePerSecond,
		));
	}
	if claim_end > 0.0 {
		b.margin(Margin::new(
			"Speed at the end claimed against the fastest it could be",
			claim_end * (1.0 - tol),
			i_hi,
			Unit::MetrePerSecond,
		));
		b.margin(Margin::new(
			"Speed at the end claimed against the slowest it could be",
			i_lo,
			claim_end * (1.0 + tol),
			Unit::MetrePerSecond,
		));
	}
	if claim_range > 0.0 {
		b.margin(Margin::new(
			"Distance claimed against the farthest the object could land",
			claim_range * (1.0 - tol),
			reach.0.max(0.0),
			Unit::Metre,
		));
	}

	b.assume(
		None,
		&format!(
			"The object is a point of {} with a drag area of {} (drag coefficient {} times {}).",
			Unit::Kilogram.show(mass),
			Unit::SquareMetre.show(cda),
			crate::unit::sig4(cd),
			Unit::SquareMetre.show(area)
		),
	);
	b.assume(Some("ballistic_uncertainty"), &format!("Its ballistic coefficient is only known to within {}, so each claim is judged against a fall with the coefficient that much larger and smaller.", crate::unit::pct(uncertainty)));
	b.assume(
		Some("wind_along_path"),
		&format!(
			"A steady wind of {} blows along the path.",
			Unit::MetrePerSecond.show(wind)
		),
	);
	b.assume(
		None,
		"Standard air at every height, with the ground at sea level.",
	);

	b.difficulty("Thick air near the ground", "The air gets about a thousand times thicker between the edge of space and the ground, so a falling object speeds up high and slows down low until its weight balances the drag (terminal speed).", central.peak_speed / central.impact_speed.max(1.0));
	b.difficulty("Not knowing the shape", "How fast something falls depends on its mass over its drag area, which is rarely known to better than a few tens of percent for debris that tumbles.", uncertainty);
	b.difficulty(
		"Wind",
		"A breeze carries a light object a long way; this model uses one steady value.",
		wind.abs() / 10.0,
	);

	// Geometry.
	let to_geo = |x: f64, h: f64, t: f64| {
		let (la, lo) = destination(lat, lon, bearing, x);
		GeoPoint::from_rad(la, lo, h, t)
	};
	let pts: Vec<GeoPoint> = central
		.path
		.iter()
		.map(|&(t, x, h)| to_geo(x, h, t))
		.collect();
	b.geometry.paths.push(Path {
		role: GeometryRole::Fall,
		label: "Path of the fall".to_owned(),
		points: thin(pts, 300),
	});
	b.geometry.points.push(marker(
		GeometryRole::Place,
		"Where it starts",
		lat,
		lon,
		h0,
		0.0,
	));
	let land = destination(lat, lon, bearing, central.range);
	b.geometry.points.push(marker(
		GeometryRole::Event,
		"Where it lands",
		land.0,
		land.1,
		end_h,
		central.time,
	));
	if reach.0 > 1.0 {
		b.geometry.rings.push(ring(
			GeometryRole::Impact,
			"Farthest it could land",
			lat,
			lon,
			reach.0,
			end_h,
		));
	}
	let (fall_t, fall_peak, fall_range) = (central.time, central.peak_speed, central.range);
	let _ = PI;
	let summary = move |verdict: Verdict, m: &[Margin]| {
		let core = format!(
			"The object takes about {} to fall, reaches {} at its fastest, arrives at {} and lands {} from where it started",
			Unit::Second.show(fall_t),
			Unit::MetrePerSecond.show(fall_peak),
			Unit::MetrePerSecond.show(central.impact_speed),
			Unit::Metre.show(fall_range),
		);
		match verdict {
			Verdict::CantTell if m.is_empty() => {
				format!("{core}. Nothing was claimed to compare against.")
			}
			Verdict::CantTell => {
				format!("{core}; the claim could not be judged from these values.")
			}
			Verdict::Holds => format!("{core}; the claim fits, with room to spare."),
			Verdict::Strained => {
				format!(
					"{core}; the claim fits only near the edge of what an object like this could do."
				)
			}
			Verdict::Breaks => {
				format!(
					"{core}; the claim does not fit, because of: {}.",
					m.first()
						.map(|t| t.label.to_lowercase())
						.unwrap_or_default()
				)
			}
		}
	};
	Ok(b.finish(summary, limits, r))
}

/// Time to fall from `h0` to `end` in a vacuum, thrown at speed `v0` and `angle`, s.
fn free_fall_time(h0: f64, end: f64, v0: f64, angle: f64, g: f64) -> f64 {
	let vz = v0 * sin(angle);
	// h(t) = h0 + vz·t − g·t²/2 = end
	let disc = vz * vz + 2.0 * g * (h0 - end);
	if disc < 0.0 {
		return 0.0;
	}
	(vz + sqrt(disc)) / g
}

#[cfg(test)]
mod tests {
	use super::*;

	fn body(mass: f64, cda: f64) -> Body {
		Body {
			mass,
			cda,
			wind: 0.0,
		}
	}

	#[test]
	fn a_heavy_compact_object_falls_as_if_in_a_vacuum() {
		// 1 000 kg with a drag area of 0.01 m² dropped from 100 m: air changes the time by well under 1%.
		let f = fly(
			&body(1_000.0, 0.01),
			100.0,
			0.0,
			-core::f64::consts::FRAC_PI_2,
			0.0,
			false,
		);
		let vacuum = free_fall_time(100.0, 0.0, 0.0, 0.0, 9.80665);
		assert!(
			(f.time / vacuum - 1.0).abs() < 0.01,
			"{} against {vacuum}",
			f.time
		);
	}

	#[test]
	fn a_long_fall_reaches_the_published_terminal_speed() {
		// A 80 kg skydiver with Cd·A = 0.7 m² has v_t = sqrt(2·80·9.81 / (1.225·0.7)) = 42.8 m/s at sea level.
		let f = fly(
			&body(80.0, 0.7),
			3_000.0,
			0.0,
			-core::f64::consts::FRAC_PI_2,
			0.0,
			false,
		);
		let expected = sqrt(2.0 * 80.0 * 9.80665 / (1.225 * 0.7));
		assert!(
			(f.impact_speed / expected - 1.0).abs() < 0.03,
			"{} against {expected}",
			f.impact_speed
		);
	}

	#[test]
	fn the_range_of_a_dense_projectile_matches_the_vacuum_formula() {
		// 45 degrees at 100 m/s from the ground: R = v² / g = 1 019.7 m in a vacuum.
		let f = fly(
			&body(1.0e5, 0.01),
			0.0,
			100.0,
			core::f64::consts::FRAC_PI_4,
			0.0,
			false,
		);
		assert!((f.range / 1_019.7 - 1.0).abs() < 0.01, "{}", f.range);
	}
}
