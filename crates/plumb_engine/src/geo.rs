//! Geometry for the globe: points, paths and rings in latitude, longitude, altitude and time,
//! plus great-circle helpers on a spherical Earth.
//!
//! Unlike the physical inputs, which are in radians, geometry is written in degrees
//! (the unit every map and globe library expects). Field names carry the unit.

use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;

use crate::math::R_EARTH;
use crate::math::acos;
use crate::math::asin;
use crate::math::atan2;
use crate::math::cos;
use crate::math::deg;
use crate::math::rad;
use crate::math::sin;
use crate::math::sqrt;
use crate::math::wrap_pi;

/// A place on the globe at a moment in time.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct GeoPoint {
	/// Latitude in degrees, north positive.
	pub lat_deg: f64,
	/// Longitude in degrees, east positive, in `(-180, 180]`.
	pub lon_deg: f64,
	/// Height above sea level, metres.
	pub alt_m: f64,
	/// Seconds since the start of the event (the instrument says which event).
	pub t_s: f64,
}

impl GeoPoint {
	/// Build a point from radians, normalising the longitude.
	pub fn from_rad(lat: f64, lon: f64, alt_m: f64, t_s: f64) -> Self {
		Self {
			lat_deg: deg(lat),
			lon_deg: deg(wrap_pi(lon)),
			alt_m,
			t_s,
		}
	}
}

/// What a piece of geometry is for, so the app can pick a style.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum GeometryRole {
	/// A flight path going up and out (an ascent).
	Ascent,
	/// The point on the ground directly below a craft over time.
	GroundTrack,
	/// A path back to the ground.
	Return,
	/// A path between two places.
	Route,
	/// A sight line or similar.
	Sightline,
	/// The edge of how far something could be seen.
	Horizon,
	/// A front of sound that has travelled for a given time.
	SoundFront,
	/// The farthest reach of a mover in the time available.
	Reach,
	/// A direction on the ground, such as a shadow.
	Direction,
	/// The place an observer or event is.
	Place,
	/// A named moment on a path, such as staging.
	Event,
	/// A path through the air of something falling or thrown.
	Fall,
	/// The ground where something could land, as a circle.
	Impact,
	/// A ring around an explosion where the blast reaches a stated strength.
	Blast,
}

/// A line through space and time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Path {
	/// What the path is.
	pub role: GeometryRole,
	/// A short plain label.
	pub label: String,
	/// Points in order of time.
	pub points: Vec<GeoPoint>,
}

/// A closed circle on the ground: every point is the same distance from the centre.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Ring {
	/// What the ring is.
	pub role: GeometryRole,
	/// A short plain label.
	pub label: String,
	/// Latitude of the centre, degrees.
	pub center_lat_deg: f64,
	/// Longitude of the centre, degrees.
	pub center_lon_deg: f64,
	/// Distance from the centre along the ground, metres.
	pub radius_m: f64,
	/// The ring drawn as a closed list of points (first point repeated at the end).
	pub points: Vec<GeoPoint>,
}

/// A single labelled place.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Marker {
	/// What the marker is.
	pub role: GeometryRole,
	/// A short plain label.
	pub label: String,
	/// Where and when.
	pub at: GeoPoint,
}

/// Everything an instrument wants drawn on the globe.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
pub struct Geometry {
	/// Lines: ascents, ground tracks, return arcs, routes.
	pub paths: Vec<Path>,
	/// Circles on the ground: horizons, sound fronts, reach.
	pub rings: Vec<Ring>,
	/// Single places and events.
	pub points: Vec<Marker>,
}

/// The point reached by travelling `distance` metres along the ground from
/// `(lat, lon)` (radians) on initial bearing `bearing` (radians clockwise from north).
pub fn destination(lat: f64, lon: f64, bearing: f64, distance: f64) -> (f64, f64) {
	let d = distance / R_EARTH;
	let lat2 = asin(sin(lat) * cos(d) + cos(lat) * sin(d) * cos(bearing));
	let lon2 = lon
		+ atan2(
			sin(bearing) * sin(d) * cos(lat),
			cos(d) - sin(lat) * sin(lat2),
		);
	(lat2, wrap_pi(lon2))
}

/// Great-circle distance in metres between two points given in radians (haversine form).
pub fn distance(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
	let dlat = lat2 - lat1;
	let dlon = lon2 - lon1;
	let a = sin(dlat / 2.0).powi(2) + cos(lat1) * cos(lat2) * sin(dlon / 2.0).powi(2);
	2.0 * R_EARTH * asin(sqrt(a.clamp(0.0, 1.0)))
}

/// Initial bearing (radians clockwise from north) from point 1 to point 2.
pub fn bearing(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
	let dlon = lon2 - lon1;
	atan2(
		sin(dlon) * cos(lat2),
		cos(lat1) * sin(lat2) - sin(lat1) * cos(lat2) * cos(dlon),
	)
}

/// Angle at the Earth's centre between two points, radians.
pub fn central_angle(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
	let c = sin(lat1) * sin(lat2) + cos(lat1) * cos(lat2) * cos(lon2 - lon1);
	acos(c.clamp(-1.0, 1.0))
}

/// A ring of `n` points around `(lat, lon)` (radians) at ground distance `radius` metres.
pub fn ring(
	role: GeometryRole,
	label: impl Into<String>,
	lat: f64,
	lon: f64,
	radius: f64,
	alt_m: f64,
) -> Ring {
	let n = 120;
	// A ring cannot be larger than half the way round the Earth.
	let radius = radius.clamp(0.0, core::f64::consts::PI * R_EARTH);
	let points = (0..=n)
		.map(|i| {
			let b = crate::math::TAU * f64::from(i) / f64::from(n);
			let (la, lo) = destination(lat, lon, b, radius);
			GeoPoint::from_rad(la, lo, alt_m, 0.0)
		})
		.collect();
	Ring {
		role,
		label: label.into(),
		center_lat_deg: deg(lat),
		center_lon_deg: deg(wrap_pi(lon)),
		radius_m: radius,
		points,
	}
}

/// A marker at `(lat, lon)` given in degrees-free radians.
pub fn marker(
	role: GeometryRole,
	label: impl Into<String>,
	lat: f64,
	lon: f64,
	alt_m: f64,
	t_s: f64,
) -> Marker {
	Marker {
		role,
		label: label.into(),
		at: GeoPoint::from_rad(lat, lon, alt_m, t_s),
	}
}

/// Keep at most `max` points of a path, always keeping the first and last.
pub fn thin(points: Vec<GeoPoint>, max: usize) -> Vec<GeoPoint> {
	if points.len() <= max || max < 2 {
		return points;
	}
	let last = points.len() - 1;
	(0..max).map(|i| points[i * last / (max - 1)]).collect()
}

/// Convert degrees to radians where a caller thinks in degrees. Re-exported for convenience.
pub fn to_rad(d: f64) -> f64 {
	rad(d)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn quarter_turn_along_the_equator() {
		let (la, lo) = destination(0.0, 0.0, rad(90.0), core::f64::consts::FRAC_PI_2 * R_EARTH);
		assert!(la.abs() < 1e-12);
		assert!((lo - core::f64::consts::FRAC_PI_2).abs() < 1e-12);
	}

	#[test]
	fn distance_round_trip() {
		let (la, lo) = destination(rad(26.0), rad(-97.0), rad(70.0), 123_456.0);
		let d = distance(rad(26.0), rad(-97.0), la, lo);
		assert!((d - 123_456.0).abs() < 1e-3);
	}

	#[test]
	fn ring_points_are_equidistant() {
		let r = ring(
			GeometryRole::Horizon,
			"x",
			rad(10.0),
			rad(20.0),
			50_000.0,
			0.0,
		);
		for p in &r.points {
			let d = distance(rad(10.0), rad(20.0), rad(p.lat_deg), rad(p.lon_deg));
			assert!((d - 50_000.0).abs() < 1.0);
		}
	}
}
