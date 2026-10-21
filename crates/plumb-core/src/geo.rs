//! Geodesy on a spherical Earth, plus a flat local frame for small areas.

use crate::model::LngLat;

const EARTH_RADIUS_M: f64 = 6_371_008.8;
const RAD: f64 = std::f64::consts::PI / 180.0;

/// Great-circle distance in metres (haversine).
pub fn distance(a: LngLat, b: LngLat) -> f64 {
	let d_lat = (b.lat() - a.lat()) * RAD;
	let d_lng = (b.lng() - a.lng()) * RAD;
	let h = (d_lat / 2.0).sin().powi(2)
		+ (a.lat() * RAD).cos() * (b.lat() * RAD).cos() * (d_lng / 2.0).sin().powi(2);
	2.0 * EARTH_RADIUS_M * h.sqrt().min(1.0).asin()
}

/// Initial bearing from `a` to `b`, degrees clockwise from north in `[0, 360)`.
pub fn bearing(a: LngLat, b: LngLat) -> f64 {
	let phi1 = a.lat() * RAD;
	let phi2 = b.lat() * RAD;
	let d_lambda = (b.lng() - a.lng()) * RAD;
	let y = d_lambda.sin() * phi2.cos();
	let x = phi1.cos() * phi2.sin() - phi1.sin() * phi2.cos() * d_lambda.cos();
	normalise_degrees(y.atan2(x) / RAD)
}

/// The point `distance_m` from `origin` along `bearing_deg`.
pub fn destination(origin: LngLat, bearing_deg: f64, distance_m: f64) -> LngLat {
	let delta = distance_m / EARTH_RADIUS_M;
	let theta = bearing_deg * RAD;
	let phi1 = origin.lat() * RAD;
	let lambda1 = origin.lng() * RAD;
	let phi2 = (phi1.sin() * delta.cos() + phi1.cos() * delta.sin() * theta.cos()).asin();
	let lambda2 = lambda1
		+ (theta.sin() * delta.sin() * phi1.cos()).atan2(delta.cos() - phi1.sin() * phi2.sin());
	LngLat(lambda2 / RAD, phi2 / RAD)
}

/// Wraps degrees into `[0, 360)`.
pub fn normalise_degrees(degrees: f64) -> f64 {
	((degrees % 360.0) + 360.0) % 360.0
}

/// Smallest absolute difference between two bearings, in `[0, 180]`.
pub fn angular_difference(a: f64, b: f64) -> f64 {
	let d = (normalise_degrees(a) - normalise_degrees(b)).abs();
	if d > 180.0 { 360.0 - d } else { d }
}

/// Metres east and north of `origin` (equirectangular; well under a metre of error across a
/// city).
pub fn to_local(origin: LngLat, point: LngLat) -> (f64, f64) {
	let per_lat = EARTH_RADIUS_M * RAD;
	let per_lng = per_lat * (origin.lat() * RAD).cos();
	(
		(point.lng() - origin.lng()) * per_lng,
		(point.lat() - origin.lat()) * per_lat,
	)
}

/// Inverse of [`to_local`].
pub fn from_local(origin: LngLat, (x, y): (f64, f64)) -> LngLat {
	let per_lat = EARTH_RADIUS_M * RAD;
	let per_lng = per_lat * (origin.lat() * RAD).cos();
	LngLat(origin.lng() + x / per_lng, origin.lat() + y / per_lat)
}

/// Intersection points of two circles: none, one or two.
pub fn circle_intersections(c1: LngLat, r1: f64, c2: LngLat, r2: f64) -> Vec<LngLat> {
	let (x2, y2) = to_local(c1, c2);
	let d = x2.hypot(y2);
	if d == 0.0 || d > r1 + r2 || d < (r1 - r2).abs() {
		return Vec::new();
	}
	let a = (r1 * r1 - r2 * r2 + d * d) / (2.0 * d);
	let h = (r1 * r1 - a * a).max(0.0).sqrt();
	let mx = a * x2 / d;
	let my = a * y2 / d;
	if h == 0.0 {
		return vec![from_local(c1, (mx, my))];
	}
	vec![
		from_local(c1, (mx - h * y2 / d, my + h * x2 / d)),
		from_local(c1, (mx + h * y2 / d, my - h * x2 / d)),
	]
}

/// Area of a simple ring, square metres.
pub fn polygon_area(ring: &[LngLat]) -> f64 {
	let Some(&origin) = ring.first() else {
		return 0.0;
	};
	if ring.len() < 3 {
		return 0.0;
	}
	let mut sum = 0.0;
	for i in 0..ring.len() {
		let (x1, y1) = to_local(origin, ring[i]);
		let (x2, y2) = to_local(origin, ring[(i + 1) % ring.len()]);
		sum += x1 * y2 - x2 * y1;
	}
	sum.abs() / 2.0
}

/// Even-odd point-in-ring test.
pub fn point_in_polygon(point: LngLat, ring: &[LngLat]) -> bool {
	let mut inside = false;
	let mut j = ring.len().wrapping_sub(1);
	for i in 0..ring.len() {
		let (xi, yi) = (ring[i].lng(), ring[i].lat());
		let (xj, yj) = (ring[j].lng(), ring[j].lat());
		if (yi > point.lat()) != (yj > point.lat())
			&& point.lng() < (xj - xi) * (point.lat() - yi) / (yj - yi) + xi
		{
			inside = !inside;
		}
		j = i;
	}
	inside
}

/// A polygon: outer ring first, then holes. Rings are closed.
pub type Polygon = Vec<Vec<LngLat>>;

const METRES_PER_DEGREE: f64 = 111_320.0;

/// A flat frame over a small bounding box: metres east and north of its centre. This is the
/// frame the wildfire analysis was calibrated in, kept for exact parity with it.
#[derive(Debug, Clone, Copy)]
pub struct LocalFrame {
	origin: LngLat,
	cos_lat: f64,
}

impl LocalFrame {
	/// A frame centred on `origin`.
	pub fn new(origin: LngLat) -> Self {
		Self {
			origin,
			cos_lat: (origin.lat() * RAD).cos(),
		}
	}

	/// `(east, north)` metres from the frame origin.
	pub fn to_metres(&self, point: LngLat) -> (f64, f64) {
		(
			(point.lng() - self.origin.lng()) * METRES_PER_DEGREE * self.cos_lat,
			(point.lat() - self.origin.lat()) * METRES_PER_DEGREE,
		)
	}

	/// Straight-line ground distance, metres.
	pub fn distance(&self, a: LngLat, b: LngLat) -> f64 {
		let (ax, ay) = self.to_metres(a);
		let (bx, by) = self.to_metres(b);
		(ax - bx).hypot(ay - by)
	}
}

/// Even-odd containment across all rings, so holes are respected.
pub fn polygon_contains(polygon: &Polygon, point: LngLat) -> bool {
	let mut inside = false;
	for ring in polygon {
		let mut j = ring.len().wrapping_sub(1);
		for i in 0..ring.len() {
			let (xi, yi) = (ring[i].lng(), ring[i].lat());
			let (xj, yj) = (ring[j].lng(), ring[j].lat());
			if (yi > point.lat()) != (yj > point.lat())
				&& point.lng() < (xj - xi) * (point.lat() - yi) / (yj - yi) + xi
			{
				inside = !inside;
			}
			j = i;
		}
	}
	inside
}

/// Shortest ground distance from `point` to any ring edge, metres; 0 when inside.
pub fn distance_to_polygons(frame: &LocalFrame, polygons: &[Polygon], point: LngLat) -> f64 {
	let mut best = f64::INFINITY;
	let (px, py) = frame.to_metres(point);
	for polygon in polygons {
		if polygon_contains(polygon, point) {
			return 0.0;
		}
		for ring in polygon {
			for pair in ring.windows(2) {
				let (ax, ay) = frame.to_metres(pair[0]);
				let (bx, by) = frame.to_metres(pair[1]);
				let (dx, dy) = (bx - ax, by - ay);
				let length_sq = dx * dx + dy * dy;
				let t = if length_sq == 0.0 {
					0.0
				} else {
					(((px - ax) * dx + (py - ay) * dy) / length_sq).clamp(0.0, 1.0)
				};
				best = best.min((px - (ax + t * dx)).hypot(py - (ay + t * dy)));
			}
		}
	}
	best
}

/// Total length of every ring edge, metres.
pub fn perimeter_length(frame: &LocalFrame, polygons: &[Polygon]) -> f64 {
	polygons
		.iter()
		.flatten()
		.flat_map(|ring| ring.windows(2))
		.map(|pair| frame.distance(pair[0], pair[1]))
		.sum()
}

/// Mean of a set of points, or `None` when empty.
pub fn centroid(points: &[LngLat]) -> Option<LngLat> {
	if points.is_empty() {
		return None;
	}
	let n = points.len() as f64;
	let (lng, lat) = points
		.iter()
		.fold((0.0, 0.0), |(x, y), p| (x + p.lng(), y + p.lat()));
	Some(LngLat(lng / n, lat / n))
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn destination_round_trips_distance_and_bearing() {
		let origin = LngLat(4.48, 51.92);
		let there = destination(origin, 63.0, 1234.0);
		assert!((distance(origin, there) - 1234.0).abs() < 1e-6);
		assert!((bearing(origin, there) - 63.0).abs() < 1e-6);
	}

	#[test]
	fn wraps_angles() {
		assert!((angular_difference(350.0, 10.0) - 20.0).abs() < 1e-12);
		assert!((normalise_degrees(-90.0) - 270.0).abs() < 1e-12);
	}

	#[test]
	fn crosses_circles_in_two_places() {
		let a = LngLat(0.0, 0.0);
		let b = destination(a, 90.0, 1000.0);
		let points = circle_intersections(a, 600.0, b, 600.0);
		assert_eq!(points.len(), 2);
		for p in points {
			assert!((distance(a, p) - 600.0).abs() < 0.5);
		}
	}

	#[test]
	fn measures_and_contains_squares() {
		let ring = vec![
			LngLat(0.0, 0.0),
			LngLat(0.01, 0.0),
			LngLat(0.01, 0.01),
			LngLat(0.0, 0.01),
		];
		assert!((polygon_area(&ring) / 1_236_000.0 - 1.0).abs() < 0.01);
		assert!(point_in_polygon(LngLat(0.005, 0.005), &ring));
		assert!(!point_in_polygon(LngLat(0.02, 0.005), &ring));
	}
}
