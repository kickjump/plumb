//! NASA GIBS EPSG:4326 geographic WMTS tile grid and layer catalogue.
//!
//! # GIBS imagery tile grid
//!
//! NASA GIBS serves 512 × 512 geographic tiles in `EPSG:4326` with origin at
//! 180° W, 90° N (`row` increasing south, `col` increasing east). At level `z`
//! (`0..=8`), each tile spans `288.0 / 2^z` degrees in both longitude and
//! latitude, matching `crates/plumb_globe`'s imagery addressing.

use chrono::NaiveDate;

use crate::types::BBox;

/// Default NASA GIBS WMTS EPSG:4326 base URL.
pub const GIBS_BASE_URL: &str = "https://gibs.earthdata.nasa.gov/wmts/epsg4326/best";

/// Number of tile columns per GIBS EPSG:4326 zoom level (`0..=8`).
pub const GIBS_WIDTHS: [u32; 9] = [2, 3, 5, 10, 20, 40, 80, 160, 320];

/// Number of tile rows per GIBS EPSG:4326 zoom level (`0..=8`).
pub const GIBS_HEIGHTS: [u32; 9] = [1, 2, 3, 5, 10, 20, 40, 80, 160];

/// Static specification of a supported NASA GIBS WMTS layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GibsLayerSpec {
	/// Official NASA GIBS WMTS layer identifier.
	pub id: &'static str,
	/// WMTS `TileMatrixSet` name (`250m` or `500m`).
	pub tile_matrix_set: &'static str,
	/// File format extension (`jpeg` or `png`).
	pub format: &'static str,
	/// HTTP `Content-Type` header value.
	pub content_type: &'static str,
	/// Earliest available UTC date (`YYYY-MM-DD`) published by NASA GIBS.
	pub earliest_date: &'static str,
}

/// Supported NASA GIBS imagery layers matching Plumb's globe renderer.
pub const GIBS_LAYERS: &[GibsLayerSpec] = &[
	GibsLayerSpec {
		id: "VIIRS_NOAA20_CorrectedReflectance_TrueColor",
		tile_matrix_set: "250m",
		format: "jpeg",
		content_type: "image/jpeg",
		earliest_date: "2018-01-05",
	},
	GibsLayerSpec {
		id: "VIIRS_SNPP_CorrectedReflectance_TrueColor",
		tile_matrix_set: "250m",
		format: "jpeg",
		content_type: "image/jpeg",
		earliest_date: "2015-11-24",
	},
	GibsLayerSpec {
		id: "MODIS_Terra_CorrectedReflectance_TrueColor",
		tile_matrix_set: "250m",
		format: "jpeg",
		content_type: "image/jpeg",
		earliest_date: "2000-02-24",
	},
	GibsLayerSpec {
		id: "VIIRS_Black_Marble",
		tile_matrix_set: "500m",
		format: "png",
		content_type: "image/png",
		earliest_date: "2012-01-01",
	},
];

/// Looks up an allowlisted NASA GIBS layer by its WMTS identifier.
pub fn find_gibs_layer(layer_id: &str) -> Option<&'static GibsLayerSpec> {
	GIBS_LAYERS.iter().find(|spec| spec.id == layer_id)
}

/// Parses and validates a GIBS UTC date string (`YYYY-MM-DD`).
///
/// # Errors
///
/// Returns an error if `date` is not a valid `YYYY-MM-DD` calendar date.
pub fn parse_gibs_date(date: &str) -> Result<NaiveDate, String> {
	NaiveDate::parse_from_str(date, "%Y-%m-%d")
		.map_err(|_| format!("invalid GIBS date `{date}`; expected YYYY-MM-DD"))
}

pub(crate) fn gibs_date_for_layer(layer: &GibsLayerSpec, date: &str) -> Result<NaiveDate, String> {
	let parsed = parse_gibs_date(date)?;
	if parsed.format("%Y-%m-%d").to_string() != date
		|| parsed < parse_gibs_date(layer.earliest_date)?
		|| parsed > chrono::Utc::now().date_naive()
	{
		return Err("invalid GIBS date for this layer".to_owned());
	}
	Ok(parsed)
}

/// Validates a GIBS EPSG:4326 `(z, row, col)` tile address.
///
/// # Errors
///
/// Returns an error if `z > 8` or `(row, col)` falls outside the level's matrix.
pub fn validate_gibs_address(z: u8, row: u32, col: u32) -> Result<(), String> {
	let idx = usize::from(z);

	if idx >= GIBS_WIDTHS.len() {
		return Err(format!("GIBS zoom level {z} out of range (expected 0..=8)"));
	}

	if col >= GIBS_WIDTHS[idx] {
		return Err(format!(
			"GIBS column {col} out of range for level {z} (max {})",
			GIBS_WIDTHS[idx] - 1
		));
	}

	if row >= GIBS_HEIGHTS[idx] {
		return Err(format!(
			"GIBS row {row} out of range for level {z} (max {})",
			GIBS_HEIGHTS[idx] - 1
		));
	}

	Ok(())
}

/// Returns the WGS 84 bounding box covered by a GIBS EPSG:4326 tile, clamped
/// to valid earth coordinates (`-180..=180`, `-90..=90`).
pub fn gibs_tile_bbox(z: u8, row: u32, col: u32) -> BBox {
	let span = 288.0 / f64::from(1_u32 << z);
	let west = (-180.0 + f64::from(col) * span).clamp(-180.0, 180.0);
	let east = (west + span).clamp(-180.0, 180.0);
	let north = (90.0 - f64::from(row) * span).clamp(-90.0, 90.0);
	let south = (north - span).clamp(-90.0, 90.0);

	BBox {
		west,
		south,
		east,
		north,
	}
}

/// Builds the upstream NASA GIBS WMTS tile URL.
pub fn gibs_upstream_url(
	base_url: &str,
	layer: &GibsLayerSpec,
	date: &str,
	z: u8,
	row: u32,
	col: u32,
) -> String {
	format!(
		"{}/{}/default/{}/{}/{z}/{row}/{col}.{}",
		base_url.trim_end_matches('/'),
		layer.id,
		date,
		layer.tile_matrix_set,
		layer.format,
	)
}

/// Returns the canonical `atlas_tiles.layer` value for a NASA GIBS layer.
pub fn gibs_storage_layer(layer_id: &str) -> String {
	format!("gibs/{layer_id}")
}
