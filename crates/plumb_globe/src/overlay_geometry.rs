use glam::DVec3;

use crate::PathPoint;
use crate::Position;
use crate::earth::AXIS_RATIO;
use crate::earth::EQUATORIAL_RADIUS;
use crate::earth::SCALE;
use crate::earth::direction;
use crate::framing::scaled;

#[derive(Clone, Copy)]
pub(crate) struct Sample {
	pub point: DVec3,
	pub horizon: f64,
	pub distance: f64,
	pub progress: f64,
}

pub(crate) fn path(points: &[PathPoint], exaggeration: f64) -> Vec<Sample> {
	let Some(first) = points.first() else {
		return Vec::new();
	};
	if !exaggeration.is_finite()
		|| exaggeration < 0.0
		|| points.iter().any(|point| {
			let p = point.position;
			!p.latitude.is_finite()
				|| p.latitude.abs() > 90.0
				|| !p.longitude.is_finite()
				|| !(p.altitude * exaggeration).is_finite()
		}) {
		return Vec::new();
	}

	let mut timed = first.time.filter(|value| value.is_finite());
	if points.windows(2).any(|pair| {
		!matches!((pair[0].time, pair[1].time), (Some(a), Some(b)) if a.is_finite() && b.is_finite() && b > a)
	}) {
		timed = None;
	}
	let time_span = timed
		.zip(points.last().and_then(|point| point.time))
		.map_or(0.0, |(first, last)| last - first);
	if time_span <= 0.0 || !time_span.is_finite() {
		timed = None;
	}

	let mut distance = 0.0;
	let mut last = first.position.to_ecef();
	let first_time = timed.unwrap_or(0.0);
	let mut samples = vec![position_with_height(
		first.position,
		exaggeration,
		distance,
		0.0,
	)];

	for pair in points.windows(2) {
		let a = pair[0].position;
		let b = pair[1].position;
		let start = direction(a.latitude, a.longitude);
		let end = direction(b.latitude, b.longitude);
		let angle = start.cross(end).length().atan2(start.dot(end));
		let tangent = (end - start * start.dot(end))
			.try_normalize()
			.unwrap_or_else(|| start.any_orthonormal_vector());
		let steps = (angle.to_degrees() / 0.25).ceil().max(1.0) as u32;
		let times = [pair[0].time.unwrap_or(0.0), pair[1].time.unwrap_or(0.0)];

		for step in 1..=steps {
			let t = f64::from(step) / f64::from(steps);
			let position = if step == steps {
				b
			} else {
				let (sin, cos) = (angle * t).sin_cos();
				let normal = start * cos + tangent * sin;
				Position::new(
					normal.z.clamp(-1.0, 1.0).asin().to_degrees(),
					normal.y.atan2(normal.x).to_degrees(),
					a.altitude + (b.altitude - a.altitude) * t,
				)
			};
			let ecef = position.to_ecef();
			distance += last.distance(ecef);
			let progress = if timed.is_some() {
				((times[0] - first_time) + t * (times[1] - times[0])) / time_span
			} else {
				distance
			};
			samples.push(position_with_height(
				position,
				exaggeration,
				distance,
				progress,
			));
			last = ecef;
		}
	}

	if timed.is_none() && distance > 0.0 {
		for sample in &mut samples {
			sample.progress /= distance;
		}
	}
	samples
}

pub(crate) fn position(position: Position) -> Sample {
	position_with_height(position, 1.0, 0.0, 0.0)
}

fn position_with_height(
	mut position: Position,
	exaggeration: f64,
	distance: f64,
	progress: f64,
) -> Sample {
	position.altitude *= exaggeration;
	// Protect the zero-altitude case from rounding when computing horizon angles.
	let point = scaled(position);
	let horizon = if position.altitude == 0.0 {
		0.0
	} else if position.altitude < 0.0 {
		-(1.0 - point.length_squared()).max(f64::EPSILON).sqrt()
	} else {
		(point.length_squared() - 1.0).max(0.0).sqrt()
	};
	Sample {
		point,
		horizon,
		distance,
		progress,
	}
}

pub(crate) fn ring(centre: Position, radius: f64) -> Vec<Sample> {
	if !radius.is_finite() || !(0.0..=20_000_000.0).contains(&radius) || radius == 0.0 {
		return Vec::new();
	}
	if !centre.latitude.is_finite() || centre.latitude.abs() > 90.0 || !centre.longitude.is_finite()
	{
		return Vec::new();
	}

	let steps = 4
		* (std::f64::consts::TAU * radius / 88_000.0)
			.ceil()
			.clamp(24.0, 1024.0) as u32;
	let positions = (0..steps).map(|step| {
		let bearing = std::f64::consts::TAU * f64::from(step) / f64::from(steps);
		PathPoint::from(destination(centre, radius, bearing))
	});
	let mut points: Vec<_> = positions.collect();
	points.push(points[0]);
	path(&points, 1.0)
}

// Vincenty's direct solution on WGS84. Unlike the inverse calculation, the
// direct iteration converges rapidly even for long and near-antipodal radii.
fn destination(centre: Position, distance: f64, bearing: f64) -> Position {
	let (sin_phi, cos_phi) = centre.latitude.to_radians().sin_cos();
	let (sin_u, cos_u) = (AXIS_RATIO * sin_phi).atan2(cos_phi).sin_cos();
	let (sin_heading, cos_heading) = bearing.sin_cos();
	let sigma_start = sin_u.atan2(cos_u * cos_heading);
	let sin_alpha = cos_u * sin_heading;
	let cos_alpha_sq = 1.0 - sin_alpha * sin_alpha;
	let u_sq = cos_alpha_sq * (1.0 / (SCALE.z * SCALE.z) - 1.0);
	let arc_scale =
		1.0 + u_sq / 16_384.0 * (4096.0 + u_sq * (-768.0 + u_sq * (320.0 - 175.0 * u_sq)));
	let arc_coefficient = u_sq / 1024.0 * (256.0 + u_sq * (-128.0 + u_sq * (74.0 - 47.0 * u_sq)));
	let arc = distance / (EQUATORIAL_RADIUS * AXIS_RATIO * arc_scale);
	let mut sigma = arc;
	for _ in 0..8 {
		let (sin, cos) = sigma.sin_cos();
		let midpoint_cosine = (2.0 * sigma_start + sigma).cos();
		let delta = arc_coefficient
			* sin
			* (midpoint_cosine
				+ arc_coefficient / 4.0
					* (cos * (2.0 * midpoint_cosine * midpoint_cosine - 1.0)
						- arc_coefficient / 6.0
							* midpoint_cosine
							* (4.0 * sin * sin - 3.0)
							* (4.0 * midpoint_cosine * midpoint_cosine - 3.0)));
		let next = arc + delta;
		if (next - sigma).abs() < 1e-13 {
			break;
		}
		sigma = next;
	}
	let (sin, cos) = sigma.sin_cos();
	let latitude_term = sin_u * sin - cos_u * cos * cos_heading;
	let latitude = (sin_u * cos + cos_u * sin * cos_heading)
		.atan2(AXIS_RATIO * sin_alpha.hypot(latitude_term));
	let longitude = (sin * sin_heading).atan2(cos_u * cos - sin_u * sin * cos_heading);
	let flattening = 1.0 - AXIS_RATIO;
	let longitude_coefficient =
		flattening / 16.0 * cos_alpha_sq * (4.0 + flattening * (4.0 - 3.0 * cos_alpha_sq));
	let midpoint_cosine = (2.0 * sigma_start + sigma).cos();
	let correction = (1.0 - longitude_coefficient)
		* flattening
		* sin_alpha
		* (sigma
			+ longitude_coefficient
				* sin
				* (midpoint_cosine
					+ longitude_coefficient
						* cos
						* (2.0 * midpoint_cosine * midpoint_cosine - 1.0)));
	Position::new(
		latitude.to_degrees(),
		centre.longitude + (longitude - correction).to_degrees(),
		0.0,
	)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn subdivides_the_short_equatorial_arc_across_the_date_line() {
		let points = [
			PathPoint::from(Position::new(0.0, 170.0, 50.0)),
			PathPoint::from(Position::new(0.0, -170.0, 150.0)),
		];
		let samples = path(&points, 2.0);
		assert!(samples.len() >= 81);
		let middle = samples[samples.len() / 2];
		assert!(middle.point.x < -1.0 && middle.point.z.abs() < 1e-12);
		let recovered = Position::from_ecef(middle.point * SCALE * EQUATORIAL_RADIUS).unwrap();
		assert!((195.0..205.0).contains(&recovered.altitude));
		let length = samples.last().unwrap().distance;
		let known = 20.0_f64.to_radians() * EQUATORIAL_RADIUS;
		assert!((length - known).abs() < 40.0);
	}

	#[test]
	fn direct_geodesic_matches_wgs84_meridian_and_equator() {
		let origin = Position::new(0.0, 0.0, 200.0);
		let north = destination(origin, 110_574.388_558, 0.0);
		assert!((north.latitude - 1.0).abs() < 1e-8);
		assert!(north.longitude.abs() < 1e-8);
		for distance in [3.0, 500_000.0, 4_000_000.0] {
			let circle = ring(origin, distance);
			let east = circle
				.iter()
				.max_by(|a, b| a.point.y.total_cmp(&b.point.y))
				.unwrap();
			let angle = east.point.y.atan2(east.point.x);
			assert!((angle * EQUATORIAL_RADIUS - distance).abs() < 1e-4);
			assert!(east.point.z.abs() < 1e-10);
			assert!(circle[0].point.distance(circle.last().unwrap().point) < 1e-14);
		}
	}
}
