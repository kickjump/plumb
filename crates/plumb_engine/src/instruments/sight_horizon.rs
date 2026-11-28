//! `sight.horizon`: how far away could something be seen, allowing for the Earth's curvature
//! and the bending of light by air?
//!
//! # Formulas
//!
//! * Every distance is measured along the ground, as the claimed distance is. From height `h`
//!   the horizon is `d = R_eff·θ` away, where `θ = arccos(R_eff / (R_eff + h))` is the angle at the
//!   Earth's centre. The straight line from the eye down to the horizon is `√(2·R_eff·h + h²)`,
//!   almost the same for a low eye but five times the ground distance from 40 000 km up.
//! * Light bends slightly downward through air, which lets an observer see a little farther.
//!   This is modelled by an effective radius `R_eff = R / (1 − k)`, where `k` is the coefficient of
//!   refraction (about 0.13 for visible light; Lindsey, "Geodetic Refraction"; Bomford,
//!   *Geodesy*, 4th ed.). The bending happens in the lowest kilometres, so `k` is averaged over the
//!   height, `k_eff = k · mean(e^(−z/8.4 km))` for `z` from 0 to `h`.
//! * The farthest an object of height `h₂` can be seen is `d(h₁) + d(h₂)`, where the two tangent
//!   points meet. Past the observer's own horizon the line of sight that grazes the ground rises
//!   again: at a ground distance `D` it is `R_eff·(1 / cos((D − d(h₁)) / R_eff) − 1)` above the
//!   surface at the object, with `R_eff` the object's, and that much of the object is hidden.
//! * The claim only *breaks* if it is beyond the reach at the highest plausible refraction too.
//!   Between the two reaches the answer is *can't tell*: the longest sightlines ever photographed
//!   (Pic de Finestrelles to Pic Gaspard, 443 km) needed unusual refraction.

use crate::error::EngineError;
use crate::error::Result;
use crate::finding::Fact;
use crate::finding::Finding;
use crate::finding::FindingBuilder;
use crate::finding::Margin;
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
use crate::math::R_EARTH;
use crate::math::atan2;
use crate::math::cos;
use crate::math::exp;
use crate::math::sqrt;
use crate::unit::Unit;
use crate::unit::pct;

/// Height over which the density of air falls by a factor of e, m. Used to weight refraction.
const REFRACTION_SCALE_HEIGHT: f64 = 8_400.0;

/// The refraction coefficient averaged over a ray from the ground up to height `h`.
fn mean_k(k: f64, h: f64) -> f64 {
	if h < 1.0 {
		return k;
	}
	k * (1.0 - exp(-h / REFRACTION_SCALE_HEIGHT)) * REFRACTION_SCALE_HEIGHT / h
}

/// The radius the Earth appears to have to a ray that reaches height `h`, once the bending of
/// light is allowed for: the bending happens near the ground, so it is averaged over the height.
pub(crate) fn effective_radius(h: f64, k: f64) -> f64 {
	R_EARTH / (1.0 - mean_k(k, h))
}

/// Distance along the ground from a point at height `h` (m) to its horizon, for refraction
/// coefficient `k`, m.
pub fn horizon_distance(h: f64, k: f64) -> f64 {
	let r_eff = effective_radius(h, k);
	// The angle at the centre has cos θ = R_eff / (R_eff + h). It is written as atan2 of the
	// tangent rather than arccos of that, because θ is tiny for a low eye and arccos loses it.
	r_eff * atan2(sqrt(h * (2.0 * r_eff + h)), r_eff)
}

/// Height of the part of an object of height `h_target` hidden by the Earth when seen from height
/// `h_obs` at ground distance `d` (m), for refraction coefficient `k`; zero if nothing is hidden.
///
/// At the farthest distance the top could be seen, the hidden height is the whole object.
pub fn hidden_height(h_obs: f64, h_target: f64, d: f64, k: f64) -> f64 {
	let beyond = d - horizon_distance(h_obs, k);
	if beyond <= 0.0 {
		return 0.0;
	}
	// Past the observer's tangent point the line of sight climbs from the ground to the object's
	// top, so the bending used is the average over that climb: the object's, not the observer's.
	let r_target = effective_radius(h_target, k);
	let angle = beyond / r_target;
	if angle >= core::f64::consts::FRAC_PI_2 {
		return f64::INFINITY;
	}
	r_target / cos(angle) - r_target
}

pub(crate) fn refraction_bound(r: &Resolved) -> Result<Option<f64>> {
	let bound = r.v("refraction_upper_bound");
	if bound == -1.0 {
		return Ok(None);
	}
	if bound < r.v("refraction_coefficient") {
		return Err(EngineError::inconsistent(
			"the refraction upper bound is below the stated coefficient",
		));
	}
	Ok(Some(bound))
}

pub(crate) fn distance_margin(
	distance: f64,
	ordinary_reach: f64,
	verified_reach: Option<f64>,
) -> Margin {
	let limit = verified_reach.filter(|&reach| distance > reach);
	let label = "Claimed distance against the estimated horizon";
	if let Some(reach) = limit {
		return Margin::new(
			"Claimed distance against the horizon under the stated upper bounds",
			distance,
			reach,
			Unit::Kilometre,
		);
	}
	Margin::new(label, distance, ordinary_reach, Unit::Kilometre).as_estimate()
}

pub(crate) fn spec() -> InstrumentSpec {
	let bomford = || {
		Source::new(
			"Bomford, Geodesy, 4th ed. (refraction coefficient about 0.13)",
			"https://en.wikipedia.org/wiki/Atmospheric_refraction",
		)
	};
	let mut inputs = vec![
		InputSpec::quantity("observer_height", "Height of the eye above sea level", Unit::Metre, (0.0, 4.0e7), (1.5, 1.7, 1.9))
			.help("How high above sea level the observer's eyes (or camera) are.")
			.source(Source::note("Typical standing adult eye height")),
		InputSpec::quantity("target_height", "Height of the top of the object", Unit::Metre, (0.0, 4.0e7), (90.0, 100.0, 110.0))
			.help("How high above sea level the top of the thing being looked at is. For something in the air, this is its altitude.")
			.source(Source::note("Example value")),
		InputSpec::setting("distance", "Claimed distance to the object", Unit::Kilometre, (0.0, 2.0e7), 30_000.0)
			.help("How far away, along the ground, the object is said to have been. Use 0 if no distance is claimed."),
		InputSpec::setting("refraction_upper_bound", "Documented upper bound on refraction", Unit::Ratio, (-1.0, 0.8), -1.0)
			.help("−1 means unknown. Supply a supported upper bound for this particular sightline. Use zero for confirmed straight rays."),
		InputSpec::quantity("refraction_coefficient", "How much air bends light downward", Unit::Ratio, (-0.5, 0.8), (0.0, 0.13, 0.20))
			.help("Air is thicker near the ground, so light curves slightly toward the Earth, letting you see a little farther than straight lines allow (refraction). 0.13 is typical; cold air over water can reach 0.2 or more, and a hot surface can push it below zero.")
			.source(bomford()),
		InputSpec::setting("bearing_to_target", "Compass direction to the object", Unit::Radian, (0.0, crate::math::TAU), 0.0)
			.help("Only used to place the object on the globe: clockwise from north."),
	];
	inputs.extend(place_inputs("observer", "Observer", 0.0, 0.0));
	InstrumentSpec {
		id: InstrumentId::SightHorizon,
		title: "How far could it be seen?".to_owned(),
		question: "From a given height, how far away could something of a given height be seen over the curve of the Earth, and how much of it would be hidden at the claimed distance?".to_owned(),
		claim: "The object could be seen from the observer's position at the claimed distance, with at least part of it above the horizon.".to_owned(),
		inputs,
		limits: vec![
			"Buildings, hills, trees and haze are ignored: only the curve of the Earth and the bending of light are modelled. Real sight lines are shorter whenever anything else is in the way.".to_owned(),
			"The bending of light is a single average coefficient. Mirages and ducting can exceed the estimate. A documented upper bound is required to rule out a sighting on curvature grounds.".to_owned(),
			"The Earth is a sphere; sea level is used throughout, so land heights must be given above sea level.".to_owned(),
			"Whether something is bright enough or large enough to be noticed at that distance is not modelled.".to_owned(),
		],
		formulas: vec![
			Formula::new("θ = arccos(R_eff / (R_eff + h));  d = R_eff·θ", "Ground distance to the horizon from height h", wikipedia("Horizon")),
			Formula::new("R_eff = R / (1 − k)", "Earth's effective radius with refraction", bomford()),
			Formula::new("hidden = R_eff·(1 / cos((D − d₁) / R_eff) − 1)", "How much of a far object the curve hides at ground distance D", wikipedia("Horizon")),
		],
	}
}

pub(crate) fn run(r: &Resolved, limits: &[String]) -> Result<Finding> {
	let (h_o, h_t) = (r.v("observer_height"), r.v("target_height"));
	let k = r.v("refraction_coefficient");
	let dist = r.v("distance");
	let (lat, lon) = (r.v("observer_latitude"), r.v("observer_longitude"));
	let bearing = r.v("bearing_to_target");
	if !(h_o.is_finite() && h_t.is_finite() && k < 1.0) {
		return Err(EngineError::inconsistent(
			"heights must be finite and the refraction coefficient below 1",
		));
	}
	let sp = spec();
	let (k_lo, k_hi) = sp
		.inputs
		.iter()
		.find(|i| i.key == "refraction_coefficient")
		.map_or((0.0, 0.2), |i| (i.plausible.low, i.plausible.high));
	let d_o = horizon_distance(h_o, k);
	let d_t = horizon_distance(h_t, k);
	let reach = d_o + d_t;
	let reach_straight = horizon_distance(h_o, 0.0) + horizon_distance(h_t, 0.0);
	let bound = refraction_bound(r)?;
	// A height the caller supplied is their number, not a gap to fill: only a height that took
	// its default may be widened to the high end of the plausible range for the best case.
	let favourable_height = |key: &str, shown: f64| {
		if !r.defaulted.iter().any(|defaulted| defaulted == key) {
			return shown;
		}
		sp.inputs
			.iter()
			.find(|input| input.key == key)
			.map_or(shown, |input| shown.max(input.plausible.high))
	};
	let h_o_high = favourable_height("observer_height", h_o);
	let h_t_high = favourable_height("target_height", h_t);
	let reach_at = |coefficient: f64| {
		horizon_distance(h_o_high, coefficient) + horizon_distance(h_t_high, coefficient)
	};
	let reach_bent = reach_at(bound.unwrap_or(k.max(k_hi)));
	let verified_reach = bound.map(reach_at);

	let mut b = FindingBuilder::new(InstrumentId::SightHorizon, &sp.claim);
	let hidden = hidden_height(h_o, h_t, dist, k);
	let visible_fraction = if dist <= 0.0 {
		f64::NAN
	} else if h_t <= 0.0 {
		if dist <= d_o { 1.0 } else { 0.0 }
	} else {
		(1.0 - hidden / h_t).clamp(0.0, 1.0)
	};
	if dist > 0.0 {
		b.margin(distance_margin(dist, reach, verified_reach));
		b.fact(Fact::new(
			"hidden_height",
			"Height of the object hidden behind the curve at the claimed distance",
			hidden.min(h_t),
			Unit::Metre,
		));
		b.fact(Fact::new(
			"visible_fraction",
			"Share of the object's height that would show",
			visible_fraction,
			Unit::Fraction,
		));
	}
	b.fact(
		Fact::new(
			"horizon_distance",
			"Distance from the observer to their own horizon",
			d_o,
			Unit::Kilometre,
		)
		.between(horizon_distance(h_o, 0.0), horizon_distance(h_o, k_hi)),
	);
	b.fact(Fact::new(
		"target_horizon_distance",
		"Distance from the object to its own horizon",
		d_t,
		Unit::Kilometre,
	));
	b.fact(
		Fact::new(
			"max_sight_distance",
			"Farthest the top of the object could be seen",
			reach,
			Unit::Kilometre,
		)
		.between(
			reach_straight.min(reach_bent),
			reach_straight.max(reach_bent),
		),
	);
	b.fact(Fact::new(
		"horizon_distance_without_bending",
		"Observer's horizon if light travelled in straight lines",
		horizon_distance(h_o, 0.0),
		Unit::Kilometre,
	));

	b.assume(
		Some("refraction_coefficient"),
		&format!(
			"Air bends light downward with a coefficient of {}; the plausible range is {} to {}.",
			crate::unit::sig4(k),
			crate::unit::sig4(k_lo),
			crate::unit::sig4(k_hi)
		),
	);
	b.assume(None, "The line of sight is clear apart from the curve of the Earth: no hills, buildings, haze or waves in the way.");

	let curve = if reach > 0.0 {
		(dist / reach).min(2.0)
	} else {
		0.0
	};
	b.difficulty(
		"The Earth curves away",
		"The ground drops away below a straight line of sight: about 8 cm over the first kilometre and 8 m over 10 km (the drop grows with the square of the distance), so far objects have their lower part hidden.",
		0.2 + curve,
	);
	b.difficulty(
		"Bending of light by air",
		"Light curves slightly downward through the air (refraction), adding a few percent to how far you can see. Its strength varies with temperature layers, so it is the main uncertainty.",
		0.05 + 0.5 * ((reach_bent - reach_straight) / reach.max(1.0)).abs() * 10.0,
	);
	b.difficulty(
		"How high you are",
		"Distance to the horizon grows only with the square root of height: doubling your height adds about 41%.",
		0.1,
	);

	if dist > 0.0 {
		let target = destination(lat, lon, bearing, dist);
		b.geometry.points.push(marker(
			GeometryRole::Place,
			"Object (at the claimed distance)",
			target.0,
			target.1,
			h_t,
			0.0,
		));
	}
	b.geometry.rings.push(ring(
		GeometryRole::Horizon,
		"Observer's horizon",
		lat,
		lon,
		d_o,
		0.0,
	));
	b.geometry.rings.push(ring(
		GeometryRole::Sightline,
		"Farthest the top of the object could be seen",
		lat,
		lon,
		reach,
		0.0,
	));
	b.geometry
		.points
		.push(marker(GeometryRole::Place, "Observer", lat, lon, h_o, 0.0));

	let summary = move |verdict: Verdict, _m: &[Margin]| {
		if dist <= 0.0 {
			return format!(
				"From {} up, the top of something {} high could be seen out to about {} (without the bending of light: {}). No distance was claimed to compare against.",
				Unit::Metre.show(h_o),
				Unit::Metre.show(h_t),
				Unit::Kilometre.show(reach),
				Unit::Kilometre.show(reach_straight)
			);
		}
		match verdict {
			Verdict::Holds => {
				format!(
					"The top of the object could be seen from {} away: it is within the {} limit, and about {} of its height would show above the curve.",
					Unit::Kilometre.show(dist),
					Unit::Kilometre.show(reach),
					pct(visible_fraction)
				)
			}
			Verdict::Strained => {
				format!(
					"It could only just be seen from {} away: the limit is {}, and only about {} of the object's height would show above the curve.",
					Unit::Kilometre.show(dist),
					Unit::Kilometre.show(reach),
					pct(visible_fraction)
				)
			}
			Verdict::Breaks => {
				format!(
					"From {} away the whole object would be below the horizon. The greatest reach with the favourable heights and documented refraction bound is {}.",
					Unit::Kilometre.show(dist),
					Unit::Kilometre.show(reach_bent)
				)
			}
			Verdict::CantTell => {
				format!(
					"From {} away the top lies beyond the usual estimated reach of {}. The favourable heights and bending give {}. The estimate alone cannot settle the sighting.",
					Unit::Kilometre.show(dist),
					Unit::Kilometre.show(reach),
					Unit::Kilometre.show(reach_bent)
				)
			}
		}
	};
	Ok(b.finish(summary, limits, r))
}
