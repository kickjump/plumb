//! Terrarium RGB elevation encoding and Slippy Map XYZ (EPSG:3857) tile math.
//!
//! # Terrain tile grid
//!
//! Terrain elevation tiles use the standard Web Mercator Slippy Map grid
//! (`EPSG:3857`, 256 × 256 pixels, origin at 180° W, ~85.051129° N, `x`
//! increasing east, `y` increasing south, zoom `z` in `0..=14`).
//!
//! # Elevation encoding
//!
//! Each pixel stores orthometric elevation in metres (EGM2008 from Copernicus
//! GLO-30) inside an ordinary lossless 8-bit RGB PNG using the Mapzen/AWS
//! Terrarium formula:
//!
//! ```text
//! elevation_m = (R * 256.0 + G + B / 256.0) - 32768.0
//! ```
//!
//! This encodes elevations from −32,768 m to +32,767.996 m at 1/256 m
//! (~3.9 mm) vertical resolution and decodes directly in any browser's image
//! decoder or WebGPU texture sampler with no custom codec.

use std::f64::consts::PI;

use crate::types::BBox;

/// Edge length of a terrain elevation tile in pixels.
pub const TERRAIN_TILE_SIZE: u32 = 256;

/// Default zoom level for Copernicus GLO-30 terrain tiles (~38 m/px at equator).
pub const DEFAULT_TERRAIN_ZOOM: u8 = 12;

/// Maximum latitude covered by Web Mercator tiles.
pub const MAX_MERCATOR_LAT: f64 = 85.051_128_779_806_6;

const TERRARIUM_OFFSET: f64 = 32_768.0;
const TERRARIUM_MAX: f64 = 65_535.996_093_75;

/// A Slippy Map Web Mercator tile address.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct XyzTile {
	/// Zoom level (`0..=20`).
	pub z: u8,
	/// Tile column from the western edge (`0..2^z`).
	pub x: u32,
	/// Tile row from the northern edge (`0..2^z`).
	pub y: u32,
}

/// Encodes an elevation in metres into Terrarium `[R, G, B]` channels.
///
/// Non-finite inputs are encoded as `0.0` m (sea level).
pub fn encode_terrarium(elevation_m: f64) -> [u8; 3] {
	let elev = if elevation_m.is_finite() {
		elevation_m
	} else {
		0.0
	};
	let shifted = (elev + TERRARIUM_OFFSET).clamp(0.0, TERRARIUM_MAX);
	let scaled = (shifted * 256.0).round() as u32;
	let r = ((scaled >> 16) & 0xFF) as u8;
	let g = ((scaled >> 8) & 0xFF) as u8;
	let b = (scaled & 0xFF) as u8;
	[r, g, b]
}

/// Decodes Terrarium `[R, G, B]` channels back into elevation in metres.
pub fn decode_terrarium(rgb: [u8; 3]) -> f64 {
	(f64::from(rgb[0]) * 256.0 + f64::from(rgb[1]) + f64::from(rgb[2]) / 256.0) - TERRARIUM_OFFSET
}

/// Maps a WGS 84 `(lat, lon)` coordinate to a Web Mercator tile at zoom `z`,
/// returning `(tile, pixel_x, pixel_y)` where pixel coordinates are in `[0, 256)`.
pub fn xyz_for_lat_lon(lat: f64, lon: f64, z: u8) -> (XyzTile, f64, f64) {
	let n = f64::from(1_u32 << z);
	let clamped_lat = lat.clamp(-MAX_MERCATOR_LAT, MAX_MERCATOR_LAT);
	let lat_rad = clamped_lat.to_radians();

	let x_tile_f = ((lon + 180.0) / 360.0 * n).clamp(0.0, n.next_down());
	let y_tile_f = ((1.0 - (lat_rad.tan() + 1.0 / lat_rad.cos()).ln() / PI) * 0.5 * n)
		.clamp(0.0, n.next_down());

	let x = x_tile_f.floor() as u32;
	let y = y_tile_f.floor() as u32;
	let px = (x_tile_f - f64::from(x)) * f64::from(TERRAIN_TILE_SIZE);
	let py = (y_tile_f - f64::from(y)) * f64::from(TERRAIN_TILE_SIZE);

	(XyzTile { z, x, y }, px, py)
}

/// Returns the WGS 84 geographic bounding box of an XYZ Web Mercator tile.
pub fn xyz_tile_bounds(tile: XyzTile) -> BBox {
	let n = f64::from(1_u32 << tile.z);
	let west = f64::from(tile.x) / n * 360.0 - 180.0;
	let east = f64::from(tile.x + 1) / n * 360.0 - 180.0;
	let north = tile_y_to_lat(f64::from(tile.y), n);
	let south = tile_y_to_lat(f64::from(tile.y + 1), n);

	BBox {
		west,
		south,
		east,
		north,
	}
}

/// Returns the WGS 84 `(lat, lon)` of pixel center `(px + 0.5, py + 0.5)` inside `tile`.
pub fn pixel_center_to_lat_lon(tile: XyzTile, px: u32, py: u32) -> (f64, f64) {
	let n = f64::from(1_u32 << tile.z);
	let size = f64::from(TERRAIN_TILE_SIZE);
	let tx = f64::from(tile.x) + (f64::from(px) + 0.5) / size;
	let ty = f64::from(tile.y) + (f64::from(py) + 0.5) / size;
	let lon = tx / n * 360.0 - 180.0;
	let lat = tile_y_to_lat(ty, n);
	(lat, lon)
}

/// Enumerates every XYZ tile at zoom `z` intersecting `bbox`.
pub fn xyz_tiles_for_bbox(bbox: BBox, z: u8) -> Vec<XyzTile> {
	let (nw, ..) = xyz_for_lat_lon(bbox.north, bbox.west, z);
	let (se, ..) = xyz_for_lat_lon(bbox.south, bbox.east, z);
	let mut tiles = Vec::new();

	for y in nw.y..=se.y {
		for x in nw.x..=se.x {
			tiles.push(XyzTile { z, x, y });
		}
	}

	tiles
}

fn tile_y_to_lat(y: f64, n: f64) -> f64 {
	let merc = PI * (1.0 - 2.0 * y / n);
	merc.sinh().atan().to_degrees()
}

/// Encodes a row-major grid of elevations in metres into a lossless RGB8 Terrarium PNG.
///
/// # Errors
///
/// Returns an error if `elevations.len() != (width * height)` or PNG encoding fails.
#[cfg(feature = "service")]
pub fn encode_terrarium_png(
	width: u32,
	height: u32,
	elevations: &[f64],
) -> Result<Vec<u8>, String> {
	let expected = (width as usize)
		.checked_mul(height as usize)
		.ok_or_else(|| "tile dimensions overflow".to_owned())?;

	if elevations.len() != expected {
		return Err(format!(
			"expected {expected} elevation samples for {width}x{height} tile, got {}",
			elevations.len()
		));
	}

	let mut rgb = Vec::with_capacity(expected * 3);

	for &elevation in elevations {
		rgb.extend_from_slice(&encode_terrarium(elevation));
	}

	let mut out = Vec::new();
	let encoder = image::codecs::png::PngEncoder::new(&mut out);
	image::ImageEncoder::write_image(encoder, &rgb, width, height, image::ExtendedColorType::Rgb8)
		.map_err(|error| format!("failed to encode Terrarium PNG: {error}"))?;

	Ok(out)
}

/// Decodes a Terrarium RGB8 PNG back into `(width, height, elevations_m)`.
///
/// # Errors
///
/// Returns an error if the bytes are not a valid PNG image.
#[cfg(feature = "service")]
pub fn decode_terrarium_png(bytes: &[u8]) -> Result<(u32, u32, Vec<f64>), String> {
	let img = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
		.map_err(|error| format!("failed to decode Terrarium PNG: {error}"))?
		.into_rgb8();
	let (width, height) = img.dimensions();
	let elevations = img
		.pixels()
		.map(|pixel| decode_terrarium(pixel.0))
		.collect();
	Ok((width, height, elevations))
}

/// Decodes a stored Terrarium PNG tile and bilinearly samples the elevation at `(lat, lon)`.
///
/// # Errors
///
/// Returns an error if the tile PNG cannot be decoded or `(lat, lon)` falls outside `tile`.
#[cfg(feature = "service")]
pub fn sample_terrarium_png_at_lat_lon(
	tile: XyzTile,
	bytes: &[u8],
	lat: f64,
	lon: f64,
) -> Result<f64, String> {
	let (target_tile, px, py) = xyz_for_lat_lon(lat, lon, tile.z);

	if target_tile != tile {
		return Err(format!(
			"coordinate ({lat}, {lon}) falls in tile {target_tile:?}, not {tile:?}"
		));
	}

	let (width, height, elevations) = decode_terrarium_png(bytes)?;

	if width == 0 || height == 0 {
		return Err("empty terrain tile".to_owned());
	}

	// Pixel centers sit at (i + 0.5, j + 0.5).
	let sx = (px - 0.5).clamp(0.0, f64::from(width - 1));
	let sy = (py - 0.5).clamp(0.0, f64::from(height - 1));
	let x0 = sx.floor() as u32;
	let y0 = sy.floor() as u32;
	let x1 = (x0 + 1).min(width - 1);
	let y1 = (y0 + 1).min(height - 1);
	let fx = sx - f64::from(x0);
	let fy = sy - f64::from(y0);

	let at = |x: u32, y: u32| elevations[(y * width + x) as usize];
	let top = at(x0, y0) * (1.0 - fx) + at(x1, y0) * fx;
	let bottom = at(x0, y1) * (1.0 - fx) + at(x1, y1) * fx;
	Ok(top * (1.0 - fy) + bottom * fy)
}
