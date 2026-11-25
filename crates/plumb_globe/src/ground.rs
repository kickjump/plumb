//! Host-independent capture selection and ground image sampling parameters.

use crate::Position;
pub use crate::ground_wire::GroundCapture;
pub use crate::ground_wire::GroundImage;

pub(crate) const MAX_GROUND_ALTITUDE: f64 = 160_000.0;

/// Ground lighting shown while a dated photograph is visible.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum GroundLighting {
	/// Present local imagery in its acquisition light.
	#[default]
	Photograph,
	/// Show estimated exposure and cyan shadow hatching for the selected minute.
	ComputedShadows,
}

/// Builds the URL for the capture catalogue around a point and selected minute.
pub fn ground_catalogue_url(base: &str, position: Position, seconds: i64) -> String {
	let latitude = (position.latitude * 10_000.0).round() as i32;
	let longitude = (wrap(position.longitude) * 10_000.0).round() as i32;
	format!(
		"{}/ground/{latitude}/{longitude}/{seconds}",
		base.trim_end_matches('/')
	)
}

pub(crate) fn wrap(longitude: f64) -> f64 {
	(longitude + 180.0).rem_euclid(360.0) - 180.0
}

/// Chooses the acquisition closest to the selected time at this point.
/// Ties go to the finer delivered resolution, then the earlier acquisition.
pub fn closest_ground_capture(
	captures: &[GroundCapture],
	position: Position,
	seconds: i64,
) -> Option<&GroundCapture> {
	captures
		.iter()
		.filter(|capture| {
			capture
				.footprint()
				.contains(position.latitude, wrap(position.longitude))
		})
		.min_by(|a, b| {
			distance(a, seconds)
				.cmp(&distance(b, seconds))
				.then_with(|| {
					a.detail
						.metres_per_pixel
						.total_cmp(&b.detail.metres_per_pixel)
				})
				.then_with(|| a.captured.cmp(&b.captured))
		})
}

fn distance(capture: &GroundCapture, seconds: i64) -> u64 {
	let end = capture
		.captured
		.saturating_add(if capture.date_only { 86_399 } else { 0 });
	seconds.abs_diff(seconds.clamp(capture.captured, end))
}

pub(crate) struct GroundPhoto {
	pub meta: GroundCapture,
	pub views: [wgpu::TextureView; 2],
}

impl GroundPhoto {
	pub(crate) fn clearance(&self) -> f64 {
		64.0 * f64::from(self.meta.detail.metres_per_pixel)
	}

	pub(crate) fn uniform(&self, altitude: f64, lighting: GroundLighting) -> [[f32; 4]; 3] {
		let rect = |image: &GroundImage| image.bounds.map(|angle| angle.to_radians() as f32);
		let overview = self.meta.overview.as_ref();
		let detail_mix = overview.map_or(1.0, |_| 1.0 - smooth(7_000.0, 22_000.0, altitude));
		let visibility = 1.0 - smooth(25_000.0, 95_000.0, altitude);
		[
			rect(&self.meta.detail),
			rect(overview.unwrap_or(&self.meta.detail)),
			[
				visibility,
				detail_mix,
				f32::from(overview.is_some()),
				f32::from(lighting == GroundLighting::ComputedShadows),
			],
		]
	}
}

fn smooth(start: f64, end: f64, value: f64) -> f32 {
	let mix = ((value - start) / (end - start)).clamp(0.0, 1.0) as f32;
	mix * mix * (3.0 - 2.0 * mix)
}

/// Reads JPEG dimensions without decoding the image or allocating pixel storage.
pub fn ground_jpeg_size(mut bytes: &[u8]) -> Option<[u32; 2]> {
	bytes = bytes.strip_prefix(&[0xff, 0xd8])?;
	for _ in 0..256 {
		bytes = bytes.strip_prefix(&[0xff])?;
		while let [0xff, rest @ ..] = bytes {
			bytes = rest;
		}
		let (&marker, rest) = bytes.split_first()?;
		let (&[hi, lo], _) = rest.split_first_chunk::<2>()?;
		let length = usize::from(u16::from_be_bytes([hi, lo]));
		if length < 2 || matches!(marker, 0xda | 0xd9) {
			return None;
		}
		let segment = rest.get(2..length)?;
		if matches!(marker, 0xc0..=0xc2) {
			let [_, y0, y1, x0, x1, ..] = *segment else {
				return None;
			};
			return Some([
				u32::from(u16::from_be_bytes([x0, x1])),
				u32::from(u16::from_be_bytes([y0, y1])),
			]);
		}
		bytes = rest.get(length..)?;
	}
	None
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn jpeg_checks_dimensions_before_bitmap_decode() {
		let jpg = [255, 216, 255, 224, 0, 2, 255, 192, 0, 7, 8, 0, 64, 0, 128];
		assert_eq!(ground_jpeg_size(&jpg), Some([128, 64]));
		assert_eq!(ground_jpeg_size(&jpg[..14]), None);
		assert_eq!(ground_jpeg_size(&[]), None);
	}
}
