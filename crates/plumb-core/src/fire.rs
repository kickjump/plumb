//! Satellite fire records (NASA FEDS, VIIRS 375 m) and the checks that test claims against them.

use serde::Deserialize;

use crate::geo::LocalFrame;
use crate::geo::Polygon;
use crate::geo::centroid;
use crate::geo::distance_to_polygons;
use crate::geo::perimeter_length;
use crate::model::LngLat;

/// VIIRS pixels are 375 m across. Outlines traced from them overshoot the true edge by up to a
/// pixel all round, and nothing finer than a pixel can be resolved.
pub const PIXEL_M: f64 = 375.0;

/// One satellite observation of the fire.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FireStep {
	/// Estimated overpass instant, epoch ms (fractional in the snapshot).
	pub pass: f64,
	/// Area inside the cumulative outline, km².
	pub area_km2: f64,
	/// Cumulative outline.
	pub perimeter: Vec<Polygon>,
	/// Centres of pixels first seen burning in this step.
	pub detections: Vec<LngLat>,
}

/// The parts of an incident snapshot the engine reads.
#[derive(Debug, Clone, Deserialize)]
pub struct FireRecord {
	/// `[west, south, east, north]`.
	pub bbox: crate::model::Bbox,
	/// Steps in pass order.
	pub steps: Vec<FireStep>,
}

impl FireRecord {
	/// Parses the snapshot written by `scripts/fetch-incident.ts`.
	///
	/// # Errors
	///
	/// When the JSON is malformed or has no steps.
	pub fn from_json(text: &str) -> Result<Self, FireError> {
		let record: Self = serde_json::from_str(text)?;
		if record.steps.is_empty() {
			return Err(FireError::NoSteps);
		}
		Ok(record)
	}

	/// The flat frame the record was analysed in, centred on its box.
	pub fn frame(&self) -> LocalFrame {
		let crate::model::Bbox(west, south, east, north) = self.bbox;
		LocalFrame::new(LngLat(
			f64::midpoint(west, east),
			f64::midpoint(south, north),
		))
	}

	/// Index of the last pass at or before `time`.
	pub fn last_pass_before(&self, time: i64) -> Option<usize> {
		self.steps.iter().rposition(|step| step.pass <= time as f64)
	}

	/// Pass instants, rounded to whole milliseconds.
	pub fn passes(&self) -> Vec<i64> {
		self.steps
			.iter()
			.map(|step| step.pass.round() as i64)
			.collect()
	}
}

/// Why a fire record could not be read.
#[derive(Debug, thiserror::Error)]
pub enum FireError {
	/// The JSON did not parse.
	#[error("fire record is not valid JSON: {0}")]
	Json(#[from] serde_json::Error),
	/// No satellite steps.
	#[error("fire record has no satellite steps")]
	NoSteps,
}

/// How a fire claim fares, before it becomes a contract [`crate::model::Check`].
#[derive(Debug, Clone, PartialEq)]
pub struct FireFinding {
	/// The grade.
	pub grade: crate::model::Grade,
	/// One sentence.
	pub finding: String,
	/// Numbers behind it.
	pub measurements: Vec<(&'static str, f64, &'static str)>,
}

const ACRES_PER_KM2: f64 = 247.105;

/// "12,345 acres".
pub fn format_acres(km2: f64) -> String {
	format!(
		"{} acres",
		crate::text::thousands((km2 * ACRES_PER_KM2).round())
	)
}

/// Tests "the fire started here at this time" against the first pass.
pub fn check_start(
	record: &FireRecord,
	place: LngLat,
	time: i64,
	describe: impl Fn(i64) -> String,
) -> FireFinding {
	use crate::model::Grade;
	let frame = record.frame();
	let first = &record.steps[0];
	let Some(seen_at) = centroid(&first.detections) else {
		return FireFinding {
			grade: Grade::Unverifiable,
			finding: "No satellite pass saw fire.".to_owned(),
			measurements: Vec::new(),
		};
	};
	let from_outline = distance_to_polygons(&frame, &first.perimeter, place);
	let from_centre = frame.distance(place, seen_at);
	let time_ok = first.pass >= time as f64;
	let place_ok = from_outline <= PIXEL_M * 2.0;
	let finding = if time_ok {
		format!(
			"First pass after the report (≈{}) saw fire {} from the stated spot{}",
			describe(first.pass.round() as i64),
			crate::text::distance(from_centre),
			if place_ok {
				"."
			} else {
				", too far to be the same fire."
			}
		)
	} else {
		"Satellites saw fire before this time, so it started earlier than reported.".to_owned()
	};
	FireFinding {
		grade: if time_ok && place_ok {
			Grade::Holds
		} else {
			Grade::Breaks
		},
		finding,
		measurements: vec![
			("distanceFromFirstDetection", from_centre, "m"),
			("distanceFromFirstOutline", from_outline, "m"),
			("firstPass", first.pass.round(), "epoch-ms"),
		],
	}
}

/// Tests "the area had reached this size by this time" against the outlines either side,
/// allowing for edge pixels.
pub fn check_area(record: &FireRecord, area_km2: f64, time: i64) -> FireFinding {
	use crate::model::Grade;
	let frame = record.frame();
	let before = record.last_pass_before(time);
	let after = before.map_or(0, |k| k + 1);
	let seen_before = before.map_or(0.0, |k| record.steps[k].area_km2);
	let seen_after = record.steps.get(after).map(|step| step.area_km2);
	let mut measurements = vec![
		("claimedArea", area_km2, "km2"),
		("satelliteAreaBefore", seen_before, "km2"),
	];
	if let Some(after_km2) = seen_after {
		measurements.push(("satelliteAreaAfter", after_km2, "km2"));
		if area_km2 >= seen_before && area_km2 <= after_km2 {
			return FireFinding {
				grade: Grade::Holds,
				finding: format!(
					"Falls between the passes either side: {} before, {} after.",
					format_acres(seen_before),
					format_acres(after_km2)
				),
				measurements,
			};
		}
	}
	let edge_km2 =
		perimeter_length(&frame, &record.steps[before.unwrap_or(0)].perimeter) * PIXEL_M / 1e6;
	measurements.push(("edgePixelAllowance", edge_km2, "km2"));
	let gap = seen_before - area_km2;
	let percent = if seen_before > 0.0 {
		(gap.abs() / seen_before * 100.0).round()
	} else {
		0.0
	};
	let (grade, finding) = if gap > 0.0 && gap <= edge_km2 {
		(
			Grade::Holds,
			format!(
				"{percent}% under the satellite outline ({}), within what its 375 m edge pixels add.",
				format_acres(seen_before)
			),
		)
	} else if gap > 0.0 && gap <= edge_km2 * 2.0 {
		(
			Grade::Strained,
			format!(
				"{percent}% under the satellite outline ({}). Edge pixels explain up to {} of the gap; the rest needs unburnt islands or a tighter ground map.",
				format_acres(seen_before),
				format_acres(edge_km2)
			),
		)
	} else {
		(
			Grade::Breaks,
			format!(
				"Satellites outlined {} by then; a {percent}% gap is more than pixel size can explain.",
				format_acres(seen_before)
			),
		)
	};
	FireFinding {
		grade,
		finding,
		measurements,
	}
}

/// Tests "the fire came within `distance_m` of here by this time" against the edge at the
/// passes either side, to the resolution of one pixel.
pub fn check_proximity(
	record: &FireRecord,
	place: LngLat,
	distance_m: f64,
	time: i64,
) -> FireFinding {
	use crate::model::Grade;
	let frame = record.frame();
	let before = record.last_pass_before(time);
	let candidates = [before, Some(before.map_or(0, |k| k + 1))];
	let nearest = candidates
		.into_iter()
		.flatten()
		.filter(|&k| k < record.steps.len())
		.map(|k| distance_to_polygons(&frame, &record.steps[k].perimeter, place))
		.fold(f64::INFINITY, f64::min);
	let measurements = vec![
		("claimedDistance", distance_m, "m"),
		("satelliteEdgeDistance", nearest, "m"),
		("pixelSize", PIXEL_M, "m"),
	];
	if (nearest - distance_m).abs() <= PIXEL_M {
		let finding = if nearest == 0.0 {
			format!(
				"The satellite outline already covers this spot, but {} is under one 375 m pixel: from orbit, \"just short\" and \"on top\" look the same.",
				crate::text::distance(distance_m)
			)
		} else {
			format!(
				"Satellite edge {} away at the nearest pass, within one pixel of the claim.",
				crate::text::distance(nearest)
			)
		};
		return FireFinding {
			grade: Grade::Holds,
			finding,
			measurements,
		};
	}
	FireFinding {
		grade: Grade::Breaks,
		finding: format!(
			"Satellite edge {} away at the nearest pass, more than a pixel from the claimed {}.",
			crate::text::distance(nearest),
			crate::text::distance(distance_m)
		),
		measurements,
	}
}
