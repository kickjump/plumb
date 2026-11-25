//! Unit-sphere optical columns for the Sun-to-sample section of the scattering integral.

use crate::EQUATORIAL_RADIUS;

pub(crate) const HEIGHT: f64 = 100_000.0;
const SIZE: u32 = 128;
const LOG_RANGE: f64 = 5.0;

pub(crate) fn optical_columns(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::TextureView {
	let mut data = Vec::with_capacity((SIZE * SIZE * 4) as usize);

	for z in 0..SIZE {
		let elevation = (f64::from(z) / f64::from(SIZE - 1)).powi(2) * HEIGHT;
		let radius = 1.0 + elevation / EQUATORIAL_RADIUS;
		let horizon = -(1.0 - radius.recip().powi(2)).sqrt();

		for x in 0..SIZE {
			let u = f64::from(x) / f64::from(SIZE - 1);
			let cosine = horizon + (1.0 - horizon) * u * u;
			let depths = integrate(radius, cosine);
			data.extend(depths.map(|column| {
				(255.0 * column.ln_1p() / LOG_RANGE)
					.round()
					.clamp(0.0, 255.0) as u8
			}));
			data.push(255);
		}
	}

	crate::render::upload_rgba(device, queue, SIZE, SIZE, false, &data)
}

fn integrate(radius: f64, cosine: f64) -> [f64; 3] {
	const STEPS: u32 = 96;

	let outer = 1.0 + HEIGHT / EQUATORIAL_RADIUS;
	let along = radius * cosine;
	let perpendicular_squared = radius.powi(2) * (1.0 - cosine.powi(2));
	let distance = (outer.powi(2) - perpendicular_squared).max(0.0).sqrt() - along;
	let mut columns = [0.0; 3];

	for step in 0..STEPS {
		let start = distance * (f64::from(step) / f64::from(STEPS)).powi(2);
		let end = distance * (f64::from(step + 1) / f64::from(STEPS)).powi(2);
		let midway = start.midpoint(end);
		let elevation = (((along + midway).powi(2) + perpendicular_squared).sqrt() - 1.0).max(0.0)
			* EQUATORIAL_RADIUS;
		let length = (end - start) * EQUATORIAL_RADIUS;
		columns[0] += (-elevation / 8000.0).exp() * length / 8000.0;
		columns[1] += (-elevation / 1200.0).exp() * length / 1200.0;
		columns[2] += (1.0 - (elevation - 25_000.0).abs() / 15_000.0).max(0.0) * length / 25_000.0;
	}

	columns
}
