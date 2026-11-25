//! Manifest shared by atlas and the globe. The image addresses identify exact JPEG bytes.

use serde::Deserialize;
use serde::Serialize;

/// Maximum number of ground photographs returned by a discovery request.
pub const MAX_CAPTURES: u64 = 32;
/// Maximum encoded bytes per photograph, including overview and detail.
pub const MAX_CAPTURE_BYTES: usize = 2_400_000;
/// Largest dimension of a published photograph.
pub const MAX_PHOTO_EDGE: u32 = 1536;
/// Largest dimension of an overview texture.
pub const MAX_OVERVIEW_EDGE: u32 = 768;

/// One north-up WGS84 photograph cut-out.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GroundImage {
	/// SHA-256 of the served JPEG, in lowercase hex.
	pub digest: String,
	/// West, south, east and north, in degrees.
	pub bounds: [f64; 4],
	/// Pixel width and height.
	pub size: [u32; 2],
	/// Exact compressed length.
	pub bytes: u32,
	/// Approximate ground metres per delivered pixel at the centre.
	pub metres_per_pixel: f32,
}

impl GroundImage {
	/// Checks the address and numeric limits before issuing the image request.
	pub fn valid(&self) -> bool {
		let [w, s, e, n] = self.bounds;
		w >= -180.0
			&& w < e
			&& e <= 180.0
			&& s >= -85.0
			&& s < n
			&& n <= 85.0
			&& self.size.iter().all(|d| (1..=MAX_PHOTO_EDGE).contains(d))
			&& (1..=MAX_CAPTURE_BYTES as u32).contains(&self.bytes)
			&& self.metres_per_pixel.is_finite()
			&& self.metres_per_pixel > 0.0
			&& valid_digest(&self.digest)
	}

	/// Whether the coordinate is within the half-open image footprint.
	pub fn contains(&self, latitude: f64, longitude: f64) -> bool {
		let [w, s, e, n] = self.bounds;
		(w..e).contains(&longitude) && (s..n).contains(&latitude)
	}
}

/// A single acquisition, optionally delivered as both detail and an overview of the same date.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GroundCapture {
	/// Capture identifier from the publisher's catalogue.
	pub scene: String,
	/// Dataset display name.
	pub source: String,
	/// Licence identifier.
	pub licence: String,
	/// Required credit, including the acquisition year where required.
	pub credit: String,
	/// Exact acquisition second, or the start of a date or interval.
	pub captured: i64,
	/// Whether the publisher provides a day or date range without a verified time of day.
	pub date_only: bool,
	/// Inclusive end of an uncertain acquisition interval in Unix seconds.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub capture_through: Option<i64>,
	/// Native ground sampling distance in metres.
	pub native_metres: f32,
	/// Cloud percentage measured over the detail cut-out, or unavailable.
	pub cloud_percent: Option<f32>,
	/// Cloud percentage measured over the overview cut-out, or unavailable.
	pub overview_cloud_percent: Option<f32>,
	/// Detailed cut-out.
	pub detail: GroundImage,
	/// Optional larger cut-out from the same acquisition.
	pub overview: Option<GroundImage>,
}

impl GroundCapture {
	/// Validates a manifest before downloading or drawing its images.
	pub fn valid(&self) -> bool {
		(-6_000_000_000..=30_000_000_000).contains(&self.captured)
			&& (!self.date_only || self.captured.rem_euclid(86_400) == 0)
			&& self.capture_through.is_none_or(|end| {
				self.date_only
					&& end > self.captured
					&& end <= 30_000_000_000
					&& end - self.captured < 370 * 86_400
			})
			&& self.native_metres.is_finite()
			&& self.native_metres > 0.0
			&& [self.cloud_percent, self.overview_cloud_percent]
				.into_iter()
				.flatten()
				.all(|p| (0.0..=100.0).contains(&p))
			&& [&self.scene, &self.source, &self.licence, &self.credit]
				.into_iter()
				.all(|text| !text.is_empty() && text.len() <= 400)
			&& self.detail.valid()
			&& self.overview.as_ref().is_none_or(|overview| {
				overview.valid()
					&& overview.size.iter().copied().max().unwrap_or_default() <= MAX_OVERVIEW_EDGE
					&& overview.bytes + self.detail.bytes <= MAX_CAPTURE_BYTES as u32
					&& overview.contains(self.detail.bounds[1], self.detail.bounds[0])
					&& overview.bounds[2] >= self.detail.bounds[2]
					&& overview.bounds[3] >= self.detail.bounds[3]
			})
	}

	/// The largest footprint of this acquisition.
	pub fn footprint(&self) -> &GroundImage {
		self.overview.as_ref().unwrap_or(&self.detail)
	}
}

/// Checks a canonical lower-case SHA-256 address.
pub fn valid_digest(value: &str) -> bool {
	value.len() == 64
		&& value
			.bytes()
			.all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}
