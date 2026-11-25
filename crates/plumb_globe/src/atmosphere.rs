//! Solar transmittance and diffuse multiple scattering in a spherical atmosphere.

use std::sync::OnceLock;

use glam::DVec3;

use crate::EQUATORIAL_RADIUS;

pub(crate) const HEIGHT: f64 = 100_000.0;
const OUTER: f64 = 1.0 + HEIGHT / EQUATORIAL_RADIUS;
const SIZE: u32 = 128;
const MULTI: u32 = 32;
const RAYLEIGH: DVec3 = DVec3::new(0.046_416, 0.1288, 0.2224);
const MIE: f64 = 0.004_795_2;
const MIE_EXTINCTION: f64 = 0.005_328;
const OZONE: DVec3 = DVec3::new(0.016_25, 0.047_025, 0.002_125);

pub(crate) fn optical_columns(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::TextureView {
	static TABLE: OnceLock<Vec<u8>> = OnceLock::new();
	crate::render::upload_rgba(
		device,
		queue,
		SIZE,
		2 * SIZE + MULTI,
		false,
		TABLE.get_or_init(tables),
	)
}

fn tables() -> Vec<u8> {
	let texels = (SIZE * SIZE) as usize;
	let mut transmittance = Vec::with_capacity(texels);
	let mut optical_depth = Vec::with_capacity(texels);

	for z in 0..SIZE {
		let radius = radius_at(z, SIZE);
		let horizon = horizon(radius);

		for x in 0..SIZE {
			let u = f64::from(x) / f64::from(SIZE - 1);
			let cosine = horizon + (1.0 - horizon) * u * u;
			let column = columns(radius, cosine);
			transmittance.push(transmit(column));
			optical_depth.push(column);
		}
	}

	let mut data = Vec::with_capacity((SIZE * (SIZE + MULTI) * 4) as usize);

	for &sample in &transmittance {
		encode(&mut data, sample);
	}

	// The two tables share an RGBA8 texture. Only the first MULTI columns
	// of the lower table are used.
	let directions = sphere_directions();

	for z in 0..MULTI {
		let radius = radius_at(z, MULTI);

		for x in 0..MULTI {
			let cosine = f64::from(x) / f64::from(MULTI - 1) * 1.2 - 0.2;
			let sun = DVec3::new((1.0 - cosine * cosine).sqrt(), 0.0, cosine);
			encode(
				&mut data,
				multiple(radius, sun, &directions, &transmittance),
			);
		}

		data.resize(data.len() + ((SIZE - MULTI) * 4) as usize, 0);
	}

	for column in optical_depth {
		data.extend(
			column
				.to_array()
				.map(|value| (255.0 * value.ln_1p() / 5.7).clamp(0.0, 255.0).round() as u8),
		);
		data.push(255);
	}

	data
}

fn radius_at(row: u32, size: u32) -> f64 {
	1.0 + (f64::from(row) / f64::from(size - 1)).powi(2) * (OUTER - 1.0)
}

fn horizon(radius: f64) -> f64 {
	-(1.0 - radius.recip().powi(2)).max(0.0).sqrt()
}

fn transmit(column: DVec3) -> DVec3 {
	(-RAYLEIGH * column.x - MIE_EXTINCTION * column.y - OZONE * column.z).exp()
}

fn density(radius: f64) -> DVec3 {
	let height = (radius - 1.0).max(0.0) * EQUATORIAL_RADIUS;
	DVec3::new(
		(-height / 8000.0).exp() / 8000.0,
		0.68 * (-height / 1200.0).exp() / 1200.0 + 0.32 * (-height / 8500.0).exp() / 8500.0,
		(1.0 - (height - 25_000.0).abs() / 15_000.0).max(0.0) / 15_000.0,
	)
}

fn columns(radius: f64, cosine: f64) -> DVec3 {
	const STEPS: u32 = 96;

	let along = radius * cosine;
	let side = radius.powi(2) * (1.0 - cosine.powi(2));
	let distance = (OUTER.powi(2) - side).max(0.0).sqrt() - along;
	let mut total = DVec3::ZERO;
	let mut start: f64 = 0.0;

	for step in 1..=STEPS {
		let end = distance * (f64::from(step) / f64::from(STEPS)).powi(2);
		let elevation = ((along + start.midpoint(end)).powi(2) + side).sqrt();
		total += density(elevation) * ((end - start) * EQUATORIAL_RADIUS);
		start = end;
	}

	total
}

fn sample_sun(table: &[DVec3], point: DVec3, sun: DVec3) -> DVec3 {
	let radius = point.length().max(1.0);
	let horizon = horizon(radius);
	let above = point.dot(sun) / radius - horizon;
	let disc = ((above + 0.00465) / 0.0093).clamp(0.0, 1.0);

	if disc == 0.0 {
		return DVec3::ZERO;
	}

	let u = (above / (1.0 - horizon)).clamp(0.0, 1.0).sqrt() * f64::from(SIZE - 1);
	let v = ((radius - 1.0) / (OUTER - 1.0)).clamp(0.0, 1.0).sqrt() * f64::from(SIZE - 1);
	let index = u.trunc() as usize;
	let row = v.trunc() as usize;
	let right = (index + 1).min(SIZE as usize - 1);
	let lower = (row + 1).min(SIZE as usize - 1);
	let at = |x, y| table[y * SIZE as usize + x];

	at(index, row).lerp(at(right, row), u.fract()).lerp(
		at(index, lower).lerp(at(right, lower), u.fract()),
		v.fract(),
	) * (disc * disc * (3.0 - 2.0 * disc))
}

fn sphere_directions() -> [DVec3; 48] {
	std::array::from_fn(|i| {
		let z = 1.0 - (i as f64 + 0.5) / 24.0;
		let radius = (1.0 - z * z).sqrt();
		let (sin, cos) = (i as f64 * 2.399_963_229_728_653).sin_cos();
		DVec3::new(radius * cos, radius * sin, z)
	})
}

fn multiple(radius: f64, sun: DVec3, directions: &[DVec3], table: &[DVec3]) -> DVec3 {
	const STEPS: u32 = 24;
	const GROUND_ALBEDO: f64 = 0.13;

	let origin = DVec3::Z * radius;
	let mut incident = DVec3::ZERO;
	let mut feedback = DVec3::ZERO;

	for &ray in directions {
		let along = radius * ray.z;
		let side = radius.powi(2) - along.powi(2);
		let ground = ray.z < horizon(radius);
		let end_radius = if ground { 1.0 } else { OUTER };
		let end = (end_radius.powi(2) - side).max(0.0).sqrt();
		let distance = if ground { -end } else { end } - along;
		let angle = ray.dot(sun);
		let phase_rayleigh = 0.1875 * (1.0 + angle * angle);
		let phase_mie =
			0.081 / (1.64 - 1.6 * angle).powf(1.5) + 0.00384 / (1.8464 - 1.84 * angle).powf(1.5);
		let mut total = DVec3::ZERO;
		let mut start: f64 = 0.0;

		for i in 1..=STEPS {
			let u = f64::from(i) / f64::from(STEPS);
			let fraction = if ground { u * (2.0 - u) } else { u * u };
			let end = distance * fraction;
			let point = origin + ray * start.midpoint(end);
			let column = density(point.length()) * ((end - start) * EQUATORIAL_RADIUS);
			let view = transmit(total + 0.5 * column);
			let rayleigh = RAYLEIGH * column.x;
			let mie = MIE * column.y;
			incident += view
				* sample_sun(table, point, sun)
				* (phase_rayleigh * rayleigh + phase_mie * mie);
			feedback += view * (rayleigh + mie);
			total += column;
			start = end;
		}

		if ground {
			let point = origin + ray * distance;
			let reflected = GROUND_ALBEDO * transmit(total);
			incident += reflected * sample_sun(table, point, sun) * point.dot(sun).max(0.0);
			feedback += reflected;
		}
	}

	// Isotropic higher orders form a geometric series when the local medium is
	// used for the next bounce (Hillaire 2020, section 5.5).
	let count = directions.len() as f64;
	incident / (DVec3::splat(count) - feedback.min(DVec3::splat(0.9 * count)))
}

fn encode(data: &mut Vec<u8>, value: DVec3) {
	data.extend(
		value
			.to_array()
			.map(|sample| (255.0 * sample.clamp(0.0, 1.0).sqrt()).round() as u8),
	);
	data.push(255);
}
