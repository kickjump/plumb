//! `sight.obstruction`: is the line between an observer and a target blocked by something in
//! between, allowing for the curve of the Earth and the bending of light?
//!
//! # How it relates to `sight.horizon`
//!
//! `sight.horizon` asks whether the curve of the Earth alone hides the target. This adds one thing
//! in the way (a hill, a building, a ridge) at a given distance and a given height. Two things can
//! block the view, so there are two margins:
//!
//! 1. **The curve of the Earth**, exactly the margin of `sight.horizon` (the same function judges
//!    both, `distance_margin` in the `sight_horizon` module). With an obstruction of height
//!    zero nothing else can block the view, so the two instruments return the same verdict.
//! 2. **The obstruction**: the line of sight must pass above the top of it. The height of the line
//!    above sea level at the obstruction's distance is worked out on a sphere of effective radius
//!    `R_eff = R/(1 − k)` (the bending of light, as in `sight.horizon`), as the straight line from
//!    the eye to the target: in polar form about the Earth's centre, with the eye at radius `r₀`
//!    and the target at radius `r₁` an angle `θ` apart, the line is `r(φ) = r₀·cos α / cos(φ − α)`
//!    with `tan α = (r₀ − r₁·cos θ) / (r₁·sin θ)`. The height above sea level is `r(φ) − R_eff`.
//!
//! # The verdict on the obstruction
//!
//! The obstruction is judged by its **clearance** `c`, how far the line of sight passes above its
//! top, against the **error budget** `E` of the heights: the map's height uncertainty `u` for the
//! obstruction plus how much the strongest plausible bending of light lifts the line there. The
//! verdict depends only on `c` and `E`, never on how high above sea level the scene is:
//!
//! | clearance | verdict |
//! |---|---|
//! | `c ≥ E` | Holds |
//! | `0 ≤ c < E` | Strained: the view is open, but by less than the heights could be wrong |
//! | `−E ≤ c < 0` | Can't tell: blocked as given, open with the obstruction `u` lower and the strongest bending |
//! | `c < −E` | Breaks: blocked even then |
//!
//! To use the engine's one margin rule, the margin measures both heights from a reference `9E` below
//! the obstruction's top: then the obstruction needs `9E` against `9E + c` available, which is above
//! 90% exactly when `c < E` and above 100% exactly when `c < 0`. The best case asks `8E`, the same
//! with `E` taken off. An obstruction of height zero is "nothing in the way", and has no margin.
//!
//! The obstruction margin has not been checked against a real, documented sight line past a known
//! obstruction: its calibration cases are counterfactuals.
//!
//! The instrument also says the lowest height at the target's distance that would show over the
//! obstruction: the line from the eye just grazing the obstruction's top, carried on to the target.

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
use crate::input::InputSpec;
use crate::input::Resolved;
use crate::input::Source;
use crate::instrument::Formula;
use crate::instrument::InstrumentId;
use crate::instrument::InstrumentSpec;
use crate::instruments::sight_horizon::distance_margin;
use crate::instruments::sight_horizon::effective_radius;
use crate::instruments::sight_horizon::horizon_distance;
use crate::instruments::sight_horizon::refraction_bound;
use crate::instruments::wikipedia;
use crate::math::atan2;
use crate::math::cos;
use crate::math::sin;
use crate::unit::Unit;

/// Height above the sea-level surface of the straight line through a point at height `h_a` above
/// the surface at ground distance 0 and a point at height `h_b` at ground distance `d_b`, at ground
/// distance `x` from the first point, on a sphere of radius `re`. Metres.
///
/// Returns NaN when the ray does not reach the requested radial direction.
pub fn line_height(re: f64, h_a: f64, h_b: f64, d_b: f64, x: f64) -> f64 {
	let (r_a, r_b) = (re + h_a, re + h_b);
	let theta = d_b / re;
	let phi = x / re;
	let alpha = atan2(r_a - r_b * cos(theta), r_b * sin(theta));
	let c = cos(phi - alpha);
	if c <= 1e-9 {
		return f64::NAN;
	}
	(r_a * cos(alpha) / c - re).max(-re)
}

pub(crate) fn spec() -> InstrumentSpec {
	let wanted = [
		"refraction_coefficient",
		"refraction_upper_bound",
		"bearing_to_target",
		"observer_latitude",
		"observer_longitude",
	];
	let mut inputs = vec![
		InputSpec::setting("observer_height", "Height of the eye above sea level", Unit::Metre, (0.0, 4.0e7), 2.0)
			.help("How high above sea level the observer's eyes (or camera) are: the ground's height from the same map as the obstruction, plus about 1.7 m for a standing adult. Not the height above the ground.")
			.source(Source::note("Supplied by the caller from a map; the default is a person standing on a beach")),
		InputSpec::setting("target_height", "Height of the top of the target above sea level", Unit::Metre, (0.0, 4.0e7), 100.0)
			.help("How high above sea level the top of the thing being looked at is: the ground's height from the same map, plus the height of the thing itself.")
			.source(Source::note("Supplied by the caller from a map")),
	];
	inputs.extend(
		crate::instruments::sight_horizon::spec()
			.inputs
			.into_iter()
			.filter(|i| wanted.contains(&i.key.as_str())),
	);
	inputs.extend([
		InputSpec::setting("distance", "Distance to the target", Unit::Kilometre, (1.0, 2.0e7), 30_000.0)
			.help("How far away the target is, along the ground."),
		InputSpec::setting("obstruction_distance", "Distance to the obstruction", Unit::Kilometre, (1.0, 2.0e7), 10_000.0)
			.help("How far along the way to the target the thing in the middle is, along the ground from the observer. It must be nearer than the target."),
		InputSpec::setting("obstruction_height", "Height of the obstruction", Unit::Metre, (0.0, 9_000.0), 10.0)
			.help("How high the top of the thing in the way is above sea level, from a map's height data. Zero means nothing is in the way but the curve of the Earth."),
		InputSpec::setting("height_uncertainty", "Estimated height error", Unit::Metre, (0.0, 500.0), 4.0)
			.help("Use the accuracy of the map as an estimate. Copernicus GLO-30 gives less than four metres at the 90th percentile. SRTM's mission requirement was 16 m at 90%. Larger errors can occur.")
			.source(Source::new("Copernicus DEM Product Handbook: surface model, absolute vertical accuracy < 4 m LE90", "https://dataspace.copernicus.eu/sites/default/files/media/files/2024-06/geo1988-copernicusdem-spe-002_producthandbook_i5.0.pdf"))
			.source(Source::new("USGS SRTM, 16 m absolute vertical error at 90% confidence", "https://pubs.usgs.gov/of/2011/1127/srtm.html")),
		InputSpec::setting("height_error_bound", "Documented maximum error in obstruction height", Unit::Metre, (-1.0, 500.0), -1.0)
			.help("−1 means unknown. Give a supported worst-case error for this specific obstruction. Use zero only for an exact height. A map percentile does not supply a bound."),
	]);
	InstrumentSpec {
		id: InstrumentId::SightObstruction,
		title: "Is something in the way?".to_owned(),
		question: "Is the line between an observer and a target blocked by something in between, of a given height at a given distance, allowing for the curve of the Earth and the bending of light, and how tall would the target need to be to show over it?".to_owned(),
		claim: "The target could be seen from the observer's position over the obstruction and above the curve of the Earth.".to_owned(),
		inputs,
		limits: vec![
			"The obstruction is a single point at one distance and one height; a long ridge, a forest or a city is checked only at the point given, so the caller should give the point that comes closest to the line.".to_owned(),
			"The heights of the obstruction, the observer and the target are all above sea level (the ground's height plus anything standing on it); they must come from the same height data, or a height datum difference of a few metres can decide a close result. The observer's and target's heights are taken as given. A map percentile helps describe a close result. To rule out a sighting at the obstruction, provide a documented maximum height error and refraction bound.".to_owned(),
			"The obstruction margin has not been checked against a real, documented sight line past a known obstruction.".to_owned(),
			"Bending of light is one average coefficient, and unusual bending (mirages, ducting) can lift the line well beyond the plausible range.".to_owned(),
			"Haze, rain, brightness and whether anything that far away could be noticed are not modelled.".to_owned(),
			"The Earth is a sphere and the sea-level surface stands for the ground between the points: valleys below sea level or land bulges between the observer and the obstruction are not modelled.".to_owned(),
		],
		formulas: vec![
			Formula::new("r(φ) = r₀·cos α / cos(φ − α);  tan α = (r₀ − r₁·cos θ) / (r₁·sin θ)", "Height of the straight line from the eye to the target above a sphere", wikipedia("Horizon")),
			Formula::new("R_eff = R / (1 − k)", "The Earth's effective radius when light bends downward by the coefficient k", Source::new("Bomford, Geodesy, 4th ed.", "https://en.wikipedia.org/wiki/Atmospheric_refraction")),
		],
	}
}

pub(crate) fn run(r: &Resolved, limits: &[String]) -> Result<Finding> {
	let (h_o, h_t) = (r.v("observer_height"), r.v("target_height"));
	let k = r.v("refraction_coefficient");
	let dist = r.v("distance");
	let x_o = r.v("obstruction_distance");
	let h_ob = r.v("obstruction_height");
	let u = r.v("height_uncertainty");
	let (lat, lon) = (r.v("observer_latitude"), r.v("observer_longitude"));
	let bearing = r.v("bearing_to_target");
	if x_o >= dist {
		return Err(EngineError::inconsistent(
			"the obstruction must be nearer than the target: it cannot be in the way if it is at or beyond it",
		));
	}
	if k >= 1.0 {
		return Err(EngineError::inconsistent(
			"the refraction coefficient must be below 1",
		));
	}
	let sp = spec();
	let k_hi = sp
		.inputs
		.iter()
		.find(|i| i.key == "refraction_coefficient")
		.map_or(0.2, |i| i.plausible.high);
	// The best case bends light as strongly as the plausible range allows, or as the value given if
	// that is stronger: a "best case" weaker than the usual reading would be no best case.
	let bound = refraction_bound(r)?;
	let error = r.v("height_error_bound");
	if error < 0.0 && error != -1.0 {
		return Err(EngineError::inconsistent(
			"use −1 for an unknown height-error bound or give a nonnegative bound",
		));
	}
	let k_best = bound.unwrap_or(k.max(k_hi));
	let h_big = h_o.max(h_t);
	let re = effective_radius(h_big, k);
	let re_best = effective_radius(h_big, k_best);
	let line_at = line_height(re, h_o, h_t, dist, x_o);
	let line_at_best = line_height(re_best, h_o, h_t, dist, x_o);
	let reach = horizon_distance(h_o, k) + horizon_distance(h_t, k);
	// The lowest height at the target's distance that would show over the obstruction.
	let least_visible = line_height(re, h_o, h_ob, x_o, dist);
	let has_obstruction = h_ob > 0.0;
	// Clearance and the error budget of the heights (see the module documentation).
	let clearance = line_at - h_ob;
	let budget = u + (line_at_best - line_at).max(0.0);

	let mut b = FindingBuilder::new(InstrumentId::SightObstruction, &sp.claim);
	let verified_reach = bound.map(|k| horizon_distance(h_o, k) + horizon_distance(h_t, k));
	let curve = distance_margin(dist, reach, verified_reach);
	let curve_status = curve.status;
	b.margin(curve);
	let mut obstruction_status = Verdict::Holds;
	let datum = h_ob - 9.0 * budget.max(1e-3);
	if has_obstruction {
		let available = line_at - datum;
		let verified_clearance = bound
			.filter(|_| error >= 0.0)
			.map(|_| line_at_best - (h_ob - error).max(0.0));
		let mut m = Margin::new(
			&format!(
				"Height of the obstruction against the height of the line of sight over it, both measured from {} above sea level (nine times the error in the heights below the obstruction's top, so that the verdict turns on the clearance against that error and not on the height of the scene)",
				Unit::Metre.show(datum)
			),
			h_ob - datum,
			available,
			Unit::Metre,
		);
		if verified_clearance.is_some_and(|clearance| clearance < 0.0) {
			m = Margin::new(
				"Lowest documented obstruction top against highest line of sight at the obstruction",
				(h_ob - error).max(0.0),
				line_at_best,
				Unit::Metre,
			);
		} else {
			m = m.as_estimate();
		}
		obstruction_status = m.status;
		b.margin(m);
		b.fact(Fact::new(
			"height_error_budget",
			"How far the line could pass from the obstruction's top within the uncertainty of its height and of the bending of light",
			budget,
			Unit::Metre,
		));
	}

	b.fact(Fact::new(
		"line_height_at_obstruction",
		"Height of the line of sight above sea level at the obstruction",
		line_at,
		Unit::Metre,
	));
	b.fact(Fact::new(
		"clearance",
		"How far the line of sight passes above the obstruction (negative: below it)",
		line_at - h_ob,
		Unit::Metre,
	));
	if least_visible.is_finite() && has_obstruction {
		b.fact(Fact::new(
			"lowest_visible_target_height",
			"Lowest height at the target that would show over the obstruction",
			least_visible,
			Unit::Metre,
		));
	}
	b.fact(Fact::new(
		"max_sight_distance",
		"Farthest the top of the target could be seen over the curve alone",
		reach,
		Unit::Kilometre,
	));
	b.fact(Fact::new(
		"line_height_at_obstruction_with_bending",
		"The same, with the strongest plausible bending of light (or the bending given, if stronger)",
		line_at_best,
		Unit::Metre,
	));

	b.assume(
		Some("refraction_coefficient"),
		&format!(
			"Air bends light downward with a coefficient of {}; the best case uses {}.",
			crate::unit::sig4(k),
			crate::unit::sig4(k_best)
		),
	);
	b.assume(
		Some("obstruction_height"),
		&if h_ob > 0.0 {
			format!(
				"The obstruction's top is {} above sea level at {} from the observer, and the map's height may be off by up to {} (the best case takes it that much lower).",
				Unit::Metre.show(h_ob),
				Unit::Kilometre.show(x_o),
				Unit::Metre.show(u)
			)
		} else {
			"No obstruction height was given, so only the curve of the Earth can hide the target.".to_owned()
		},
	);
	b.assume(None, "The line of sight is clear apart from the curve of the Earth and the one obstruction: no other hills, buildings, haze or waves in the way.");

	b.difficulty(
		"The thing in the way",
		"A line of sight rises in a straight line while the ground below it curves away and may rise with hills; the closer the obstruction's top is to the line, the less it takes to block the view.",
		if has_obstruction {
			(1.0 - clearance / (budget.max(1e-3) * 10.0)).clamp(0.05, 3.0)
		} else {
			0.05
		},
	);
	b.difficulty(
		"The Earth curves away",
		"The ground drops away below a straight line of sight (about 8 m over 10 km), so far targets have their lower part hidden even with nothing in the way.",
		0.2 + (dist / reach.max(1.0)).min(2.0),
	);
	b.difficulty(
		"Bending of light by air",
		"Light curves slightly downward through the air, lifting the line a little above where a straight line would be; its strength varies with temperature layers.",
		0.05 + (line_at_best - line_at).abs() / line_at.abs().max(1.0),
	);

	// The line of sight, the obstruction and the target on the globe.
	let steps = 24;
	b.geometry.paths.push(Path {
		role: GeometryRole::Sightline,
		label: "Line of sight".to_owned(),
		points: (0..=steps)
			.map(|i| {
				let x = dist * f64::from(i) / f64::from(steps);
				let p = destination(lat, lon, bearing, x);
				GeoPoint::from_rad(p.0, p.1, line_height(re, h_o, h_t, dist, x).max(0.0), 0.0)
			})
			.collect(),
	});
	let ob = destination(lat, lon, bearing, x_o);
	b.geometry.points.push(marker(
		GeometryRole::Place,
		"Obstruction",
		ob.0,
		ob.1,
		h_ob,
		0.0,
	));
	let target = destination(lat, lon, bearing, dist);
	b.geometry.points.push(marker(
		GeometryRole::Place,
		"Target",
		target.0,
		target.1,
		h_t,
		0.0,
	));
	b.geometry
		.points
		.push(marker(GeometryRole::Place, "Observer", lat, lon, h_o, 0.0));

	let summary = move |verdict: Verdict, _m: &[Margin]| {
		let grazing = if least_visible.is_finite() {
			format!(
				" A target at {} would need to reach {} to clear the obstruction in the stated geometry.",
				Unit::Kilometre.show(dist),
				Unit::Metre.show(least_visible)
			)
		} else {
			" There is no finite target height in that direction along the grazing ray.".to_owned()
		};
		if has_obstruction && !line_at.is_finite() {
			return format!(
				"The model cannot draw the stated sightline through this geometry.{grazing}"
			);
		}
		let over = Unit::Metre.show(clearance);
		if !has_obstruction && matches!(verdict, Verdict::Holds | Verdict::Strained) {
			return format!(
				"With nothing in the way but the curve of the Earth, the target could be seen: it is {} away and the farthest its top could be seen is {}{}.",
				Unit::Kilometre.show(dist),
				Unit::Kilometre.show(reach),
				if verdict == Verdict::Strained {
					", so only just"
				} else {
					""
				}
			);
		}
		let curve_words = |status: Verdict| -> &'static str {
			match status {
				Verdict::CantTell => {
					" The target is also beyond the usual estimated horizon. Refraction remains uncertain."
				}
				Verdict::Strained => {
					" The target is also near the edge of what the curve of the Earth allows."
				}
				_ => "",
			}
		};
		match verdict {
			Verdict::Holds => {
				format!(
					"The line of sight clears the supplied obstruction: the line is {} above sea level at the obstruction, {} from the observer, which clears its {} top by {over}, more than the estimated favourable correction of {}, and the target is within the {} the curve of the Earth allows.",
					Unit::Metre.show(line_at),
					Unit::Kilometre.show(x_o),
					Unit::Metre.show(h_ob),
					Unit::Metre.show(budget),
					Unit::Kilometre.show(reach),
				)
			}
			Verdict::Strained => {
				if obstruction_status == Verdict::Strained {
					format!(
						"The view is only just open: the line of sight is {} above sea level at the obstruction, {} from the observer, clearing its {} top by {over}, less than the {} the heights and the bending of light could be wrong by.{}",
						Unit::Metre.show(line_at),
						Unit::Kilometre.show(x_o),
						Unit::Metre.show(h_ob),
						Unit::Metre.show(budget),
						curve_words(curve_status),
					)
				} else {
					format!(
						"The line of sight clears the obstruction by {over}, but the target is near the edge of what the curve of the Earth allows: it is {} away and the farthest its top could be seen is {}.",
						Unit::Kilometre.show(dist),
						Unit::Kilometre.show(reach),
					)
				}
			}
			Verdict::CantTell if obstruction_status == Verdict::CantTell => {
				format!(
					"The nominal line is {} relative to sea level at the obstruction, below its {} top by {}. The estimated height and refraction do not establish a blockage.{grazing}{}",
					Unit::Metre.show(line_at),
					Unit::Metre.show(h_ob),
					Unit::Metre.show(-clearance),
					curve_words(curve_status),
				)
			}
			Verdict::CantTell => {
				format!(
					"{}The target is {} away: beyond the usual estimated horizon ({}). The available bounds do not settle visibility.",
					if has_obstruction {
						format!("The line of sight clears the obstruction by {over}. ")
					} else {
						String::new()
					},
					Unit::Kilometre.show(dist),
					Unit::Kilometre.show(reach),
				)
			}
			Verdict::Breaks
				if curve_status == Verdict::Breaks && obstruction_status != Verdict::Breaks =>
			{
				format!(
					"The target is beyond the horizon: the farthest its top could be seen under the documented refraction bound is {}, and it is {} away, whatever is or is not in the way.",
					Unit::Kilometre.show(verified_reach.unwrap_or(reach)),
					Unit::Kilometre.show(dist),
				)
			}
			Verdict::Breaks => {
				format!(
					"The documented lowest obstruction top is {}. The line reaches only {} there under the documented refraction bound, so the obstruction blocks the view.{grazing}",
					Unit::Metre.show((h_ob - error).max(0.0)),
					Unit::Metre.show(line_at_best),
				)
			}
		}
	};
	Ok(b.finish(summary, limits, r))
}
