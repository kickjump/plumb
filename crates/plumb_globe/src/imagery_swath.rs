//! Display filtering for strongly coherent, orbit-aligned discontinuities in a GIBS mosaic.

use crate::imagery::EDGE;

const SIDE: usize = EDGE as usize;
const STRIDE: usize = 4;
const BAND: i32 = 10;
const ORIGINS: usize = 2 * SIDE;
const SLOPES: i32 = 17;

pub(super) fn soften(rgba: &mut [u8], latitude: f64, strip: &str) {
	let Some((origin, slope)) = boundary(rgba, latitude, strip) else {
		return;
	};
	let (pixels, _) = rgba.as_chunks_mut::<4>();
	for (y, row) in pixels.as_chunks_mut::<SIDE>().0.iter_mut().enumerate() {
		let boundary = slope.mul_add(y as f64, origin).round() as i32;
		for offset in 0..BAND {
			let west = boundary - 1 - offset;
			let east = boundary + offset;
			if west < 0 || east >= SIDE as i32 {
				continue;
			}
			let left = row[west as usize];
			let right = row[east as usize];
			if left[3] < 128 || right[3] < 128 {
				continue;
			}
			let weight = 0.5 * (1.0 - (f64::from(offset) + 0.5) / f64::from(BAND)).powi(2);
			for channel in 0..3 {
				let light_left = f64::from(left[channel]).powi(2);
				let light_right = f64::from(right[channel]).powi(2);
				row[west as usize][channel] = weight
					.mul_add(light_right - light_left, light_left)
					.sqrt()
					.round() as u8;
				row[east as usize][channel] = weight
					.mul_add(light_left - light_right, light_right)
					.sqrt()
					.round() as u8;
			}
		}
	}
}

fn boundary(rgba: &[u8], latitude: f64, strip: &str) -> Option<(f64, f64)> {
	// For daylight sun-synchronous passes, Earth rotation and inclination give
	// a narrow band of plausible slopes. Require a long, same-sign jump within
	// that band to avoid filtering isolated clouds or ordinary local edges.
	let cos_lat = latitude.to_radians().cos();
	if cos_lat < 0.42 {
		return None;
	}
	let slope = 0.15 / (cos_lat * cos_lat) + 0.068;
	let slope = if strip.starts_with("MODIS_Terra") {
		-slope
	} else {
		slope
	};
	let slopes = (0..SLOPES)
		.map(|i| slope + f64::from(i - SLOPES / 2) * 0.013)
		.collect::<Vec<_>>();
	let mut votes = vec![[0_u16; 2]; ORIGINS * SLOPES as usize];
	let mut luminance = [0_i16; SIDE];
	let mut edges = [0_i16; SIDE];
	for (y, row) in rgba
		.as_chunks::<{ SIDE * 4 }>()
		.0
		.iter()
		.enumerate()
		.step_by(STRIDE)
	{
		for (pixel, value) in row.as_chunks::<4>().0.iter().zip(&mut luminance) {
			*value = if pixel[3] >= 128 {
				(i16::from(pixel[0]) + 2 * i16::from(pixel[1]) + i16::from(pixel[2])) / 4
			} else {
				-1
			};
		}
		for (x, band) in luminance.windows(6).enumerate() {
			let x = x + 3;
			edges[x] = 0;
			if band.contains(&-1) {
				continue;
			}
			let edge = band[3] - band[2];
			let roughness = (band[0] - band[2]).abs().max((band[5] - band[3]).abs());
			let margin = (edge.abs() - roughness / 2).max(0);
			if margin >= 8 {
				edges[x] = edge.signum() * margin;
			}
		}
		for x in 3..SIDE - 3 {
			let edge = edges[x];
			if edge == 0 || edge.abs() < edges[x - 1].abs() || edge.abs() <= edges[x + 1].abs() {
				continue;
			}
			let sign = usize::from(edge < 0);
			for (j, &slope) in slopes.iter().enumerate() {
				let intercept = (SIDE as f64 / 2.0 + x as f64 - y as f64 * slope).round() as usize;
				if (1..ORIGINS - 1).contains(&intercept) {
					let i = j * ORIGINS + intercept;
					votes[i][sign] += 3;
					votes[i - 1][sign] += 1;
					votes[i + 1][sign] += 1;
				}
			}
		}
	}

	let (index, score) = votes
		.into_iter()
		.enumerate()
		.map(|(i, [left, right])| (i, left.max(right)))
		.max_by_key(|&(_, score)| score)?;
	(score >= 70).then(|| {
		let origin = (index % ORIGINS) as f64 - SIDE as f64 / 2.0;
		(origin, slopes[index / ORIGINS])
	})
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn blends_a_long_orbit_aligned_edge_only_in_its_neighbourhood() {
		let mut pixels = Vec::new();
		for y in 0..SIDE {
			for x in 0..SIDE {
				let level = if x < 90 + y / 4 { 92 } else { 52 };
				pixels.extend([level, level, level, 255]);
			}
		}
		let raw = pixels.clone();
		let (origin, slope) = boundary(&pixels, 26.0, "VIIRS_NOAA20").unwrap();
		assert!((origin - 90.0).abs() < 3.0 && (slope - 0.25).abs() < 0.018);
		soften(&mut pixels, 26.0, "VIIRS_NOAA20");
		let y = 180;
		let index = |x| (y * SIDE + x) * 4;
		assert!(pixels[index(134)] < 92);
		assert!(pixels[index(135)] > 52);
		for x in [30, 120, 165, 400] {
			assert_eq!(
				&pixels[index(x)..index(x + 1)],
				&raw[index(x)..index(x + 1)]
			);
		}
	}
}
