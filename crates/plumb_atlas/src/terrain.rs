//! Copernicus GLO-30 Digital Elevation Model (DEM) adapter and pure-Rust
//! Cloud Optimized `GeoTIFF` reader.
//!
//! Fetches public 1° × 1° Copernicus GLO-30 `GeoTIFF` cells from AWS S3 without
//! credentials (`https://copernicus-dem-30m.s3.amazonaws.com/`), decodes the
//! IEEE-754 Float32 elevation grid (supporting Deflate compression and TIFF
//! floating-point predictor 3), and cuts Slippy Map Web Mercator XYZ tiles
//! encoded as lossless Terrarium RGB PNGs.

use std::collections::HashMap;
use std::io::Read;

use flate2::read::ZlibDecoder;

use crate::elevation::TERRAIN_TILE_SIZE;
use crate::elevation::XyzTile;
use crate::elevation::encode_terrarium_png;
use crate::elevation::pixel_center_to_lat_lon;
use crate::elevation::xyz_tile_bounds;
use crate::http_client::HttpError;
use crate::http_client::PoliteHttpClient;
use crate::types::BBox;

/// Public AWS S3 base URL for Copernicus GLO-30 DEM (no credentials required).
pub const COPERNICUS_GLO30_BASE_URL: &str = "https://copernicus-dem-30m.s3.amazonaws.com";

/// Storage layer slug for Copernicus GLO-30 Terrarium terrain tiles.
pub const COPERNICUS_TERRAIN_LAYER: &str = "copernicus-glo-30";

/// Static time key used for Copernicus GLO-30 terrain tiles.
pub const COPERNICUS_TERRAIN_TIME_KEY: &str = "static";

/// Copernicus GLO-30 2022 public release timestamp (used as `acquired_at`).
pub const COPERNICUS_GLO30_RELEASE_ISO: &str = "2022-05-09T14:29:51Z";

/// Identifies a 1° × 1° Copernicus GLO-30 geocell by its lower-left integer degree.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DemCell {
	/// Integer southern latitude (`-90..=89`).
	pub lat_floor: i32,
	/// Integer western longitude (`-180..=179`).
	pub lon_floor: i32,
}

impl DemCell {
	/// Formats the Copernicus GLO-30 folder/stem name, e.g. `Copernicus_DSM_COG_10_N51_00_E004_00_DEM`.
	pub fn stem(self) -> String {
		let ns = if self.lat_floor >= 0 { 'N' } else { 'S' };
		let ew = if self.lon_floor >= 0 { 'E' } else { 'W' };
		let lat = self.lat_floor.unsigned_abs();
		let lon = self.lon_floor.unsigned_abs();
		format!("Copernicus_DSM_COG_10_{ns}{lat:02}_00_{ew}{lon:03}_00_DEM")
	}

	/// Builds the HTTPS URL for this cell's `GeoTIFF` under `base_url`.
	pub fn url(self, base_url: &str) -> String {
		let stem = self.stem();
		format!("{}/{stem}/{stem}.tif", base_url.trim_end_matches('/'))
	}
}

/// Lists every 1° × 1° DEM geocell needed to cover `bbox`.
pub fn dem_cells_for_bbox(bbox: BBox) -> Vec<DemCell> {
	let lat_min = (bbox.south.floor() as i32).clamp(-90, 89);
	let lat_max = ((bbox.north - 1e-12).floor() as i32).clamp(-90, 89);
	let lon_min = (bbox.west.floor() as i32).clamp(-180, 179);
	let lon_max = ((bbox.east - 1e-12).floor() as i32).clamp(-180, 179);

	let mut cells = Vec::new();

	for lat in lat_min..=lat_max {
		for lon in lon_min..=lon_max {
			cells.push(DemCell {
				lat_floor: lat,
				lon_floor: lon,
			});
		}
	}

	cells
}

/// Decoded single-band WGS 84 elevation grid parsed from a `GeoTIFF`.
#[derive(Clone, Debug)]
pub struct GeoTiffGrid {
	/// Grid width in pixels.
	pub width: u32,
	/// Grid height in pixels.
	pub height: u32,
	/// Longitude of pixel `(0, 0)` upper-left corner (degrees).
	pub origin_lon: f64,
	/// Latitude of pixel `(0, 0)` upper-left corner (degrees).
	pub origin_lat: f64,
	/// Longitudinal degrees per pixel (`> 0`).
	pub scale_lon: f64,
	/// Latitudinal degrees per pixel (`> 0`, southward).
	pub scale_lat: f64,
	/// Optional `NoData` sentinel value.
	pub nodata: Option<f32>,
	/// Row-major elevation values in metres.
	pub samples: Vec<f32>,
}

impl GeoTiffGrid {
	/// Creates a constant-elevation sea-level cell (for missing ocean tiles).
	pub fn sea_level(cell: DemCell) -> Self {
		Self {
			width: 2,
			height: 2,
			origin_lon: f64::from(cell.lon_floor),
			origin_lat: f64::from(cell.lat_floor + 1),
			scale_lon: 0.5,
			scale_lat: 0.5,
			nodata: None,
			samples: vec![0.0; 4],
		}
	}

	/// Parses a Float32 `GeoTIFF` (uncompressed or Deflate, tiled or stripped,
	/// predictor 1 or 3, little-endian or big-endian) into a [`GeoTiffGrid`].
	///
	/// # Errors
	///
	/// Returns an error if the bytes are not a supported `GeoTIFF`.
	pub fn parse(bytes: &[u8]) -> Result<Self, String> {
		if bytes.len() < 8 {
			return Err("TIFF buffer too short".to_owned());
		}

		let le = match &bytes[..2] {
			b"II" => true,
			b"MM" => false,
			_ => return Err("not a TIFF header (expected II or MM)".to_owned()),
		};

		let magic = read_u16(bytes, 2, le)?;

		if magic != 42 {
			return Err(format!("unsupported TIFF magic {magic} (expected 42)"));
		}

		let ifd = parse_ifd(bytes, read_u32(bytes, 4, le)? as usize, le)?;

		if ifd.bits_per_sample != 32 || ifd.sample_format != 3 {
			return Err(format!(
				"unsupported GeoTIFF sample format (bits={}, format={}; expected 32-bit float)",
				ifd.bits_per_sample, ifd.sample_format
			));
		}

		let width = ifd
			.width
			.ok_or_else(|| "GeoTIFF missing ImageWidth".to_owned())?;
		let height = ifd
			.height
			.ok_or_else(|| "GeoTIFF missing ImageLength".to_owned())?;
		let scale = ifd
			.pixel_scale
			.ok_or_else(|| "GeoTIFF missing ModelPixelScaleTag".to_owned())?;
		let tie = ifd
			.tiepoint
			.ok_or_else(|| "GeoTIFF missing ModelTiepointTag".to_owned())?;

		let origin_lon = tie[3] - tie[0] * scale[0];
		let origin_lat = tie[4] + tie[1] * scale[1];

		let total = (width as usize)
			.checked_mul(height as usize)
			.ok_or_else(|| "GeoTIFF dimensions overflow".to_owned())?;
		let mut samples = vec![0.0_f32; total];

		if let (Some(tw), Some(th)) = (ifd.tile_width, ifd.tile_length) {
			decode_tiled_samples(bytes, &ifd, width, height, tw, th, le, &mut samples)?;
		} else if !ifd.strip_offsets.is_empty() {
			decode_stripped_samples(bytes, &ifd, width, height, le, &mut samples)?;
		} else {
			return Err("GeoTIFF has neither tile nor strip layout".to_owned());
		}

		Ok(Self {
			width,
			height,
			origin_lon,
			origin_lat,
			scale_lon: scale[0],
			scale_lat: scale[1],
			nodata: ifd.nodata,
			samples,
		})
	}

	/// Bilinearly samples elevation in metres at `(lat, lon)` when inside this grid.
	pub fn sample(&self, lat: f64, lon: f64) -> Option<f64> {
		if self.width == 0 || self.height == 0 {
			return None;
		}

		let fx = (lon - self.origin_lon) / self.scale_lon - 0.5;
		let fy = (self.origin_lat - lat) / self.scale_lat - 0.5;

		let max_x = f64::from(self.width - 1);
		let max_y = f64::from(self.height - 1);

		if fx < -1.0 || fy < -1.0 || fx > max_x + 1.0 || fy > max_y + 1.0 {
			return None;
		}

		let cx = fx.clamp(0.0, max_x);
		let cy = fy.clamp(0.0, max_y);
		let x0 = cx.floor() as u32;
		let y0 = cy.floor() as u32;
		let x1 = (x0 + 1).min(self.width - 1);
		let y1 = (y0 + 1).min(self.height - 1);
		let tx = cx - f64::from(x0);
		let ty = cy - f64::from(y0);

		let v00 = self.pixel(x0, y0);
		let v10 = self.pixel(x1, y0);
		let v01 = self.pixel(x0, y1);
		let v11 = self.pixel(x1, y1);

		let top = v00 * (1.0 - tx) + v10 * tx;
		let bottom = v01 * (1.0 - tx) + v11 * tx;
		Some(top * (1.0 - ty) + bottom * ty)
	}

	fn pixel(&self, x: u32, y: u32) -> f64 {
		let val = self.samples[(y * self.width + x) as usize];

		if !val.is_finite() || self.nodata.is_some_and(|nd| (val - nd).abs() < 1e-6) {
			0.0
		} else {
			f64::from(val)
		}
	}
}

/// Fetches Copernicus GLO-30 cells covering `tile` (using the shared disk cache)
/// and renders a 256 × 256 lossless Terrarium RGB PNG.
///
/// # Errors
///
/// Returns an error if a required `GeoTIFF` cannot be fetched or decoded, or if
/// PNG encoding fails.
pub async fn build_terrain_tile_png<S: std::hash::BuildHasher>(
	http: &PoliteHttpClient,
	base_url: &str,
	tile: XyzTile,
	loaded_cells: &mut HashMap<DemCell, GeoTiffGrid, S>,
) -> Result<Vec<u8>, String> {
	let bounds = xyz_tile_bounds(tile);
	let cells = dem_cells_for_bbox(bounds);

	for cell in cells {
		if loaded_cells.contains_key(&cell) {
			continue;
		}

		let url = cell.url(base_url);
		let grid = match http.get_cached(&url).await {
			Ok(response) => GeoTiffGrid::parse(&response.body)?,
			Err(HttpError::HttpStatus { status: 404, .. }) => GeoTiffGrid::sea_level(cell),
			Err(error) => return Err(format!("failed to fetch DEM cell {}: {error}", cell.stem())),
		};
		loaded_cells.insert(cell, grid);
	}

	let size = TERRAIN_TILE_SIZE;
	let mut elevations = Vec::with_capacity((size * size) as usize);

	for py in 0..size {
		for px in 0..size {
			let (lat, lon) = pixel_center_to_lat_lon(tile, px, py);
			let cell = DemCell {
				lat_floor: (lat.floor() as i32).clamp(-90, 89),
				lon_floor: (lon.floor() as i32).clamp(-180, 179),
			};
			let elev = loaded_cells
				.get(&cell)
				.and_then(|grid| grid.sample(lat, lon))
				.unwrap_or(0.0);
			elevations.push(elev);
		}
	}

	encode_terrarium_png(size, size, &elevations)
}

/// Encodes a synthetic uncompressed little-endian Float32 single-strip `GeoTIFF`.
///
/// Useful for deterministic offline tests without committing binary files.
pub fn encode_test_geotiff(
	width: u32,
	height: u32,
	origin_lon: f64,
	origin_lat: f64,
	scale_lon: f64,
	scale_lat: f64,
	samples: &[f32],
) -> Vec<u8> {
	// Layout:
	// 0..8:      TIFF header (II, 42, ifd_offset=8)
	// 8..166:    IFD (2 + 12*12 + 4 = 150 bytes -> ends at 158, padded to 160)
	// 160..184:  ModelPixelScale (3 x f64 = 24 bytes)
	// 184..232:  ModelTiepoint   (6 x f64 = 48 bytes)
	// 232..:     Pixel data (width * height * 4 bytes)
	let pixel_scale_offset = 160_u32;
	let tiepoint_offset = 184_u32;
	let data_offset = 232_u32;
	let data_bytes = (samples.len() * 4) as u32;

	let mut buf = Vec::with_capacity(data_offset as usize + data_bytes as usize);
	buf.extend_from_slice(b"II");
	buf.extend_from_slice(&42_u16.to_le_bytes());
	buf.extend_from_slice(&8_u32.to_le_bytes());

	let entries: [(u16, u16, u32, u32); 11] = [
		(256, 4, 1, width),
		(257, 4, 1, height),
		(258, 3, 1, 32),
		(259, 3, 1, 1),
		(273, 4, 1, data_offset),
		(277, 3, 1, 1),
		(278, 4, 1, height),
		(279, 4, 1, data_bytes),
		(339, 3, 1, 3),
		(33550, 12, 3, pixel_scale_offset),
		(33922, 12, 6, tiepoint_offset),
	];

	buf.extend_from_slice(&(entries.len() as u16).to_le_bytes());

	for (tag, typ, count, val) in entries {
		buf.extend_from_slice(&tag.to_le_bytes());
		buf.extend_from_slice(&typ.to_le_bytes());
		buf.extend_from_slice(&count.to_le_bytes());
		buf.extend_from_slice(&val.to_le_bytes());
	}

	buf.extend_from_slice(&0_u32.to_le_bytes());

	while buf.len() < pixel_scale_offset as usize {
		buf.push(0);
	}

	for v in [scale_lon, scale_lat, 0.0_f64] {
		buf.extend_from_slice(&v.to_le_bytes());
	}

	for v in [0.0_f64, 0.0, 0.0, origin_lon, origin_lat, 0.0] {
		buf.extend_from_slice(&v.to_le_bytes());
	}

	for &sample in samples {
		buf.extend_from_slice(&sample.to_le_bytes());
	}

	buf
}

struct ParsedIfd {
	width: Option<u32>,
	height: Option<u32>,
	bits_per_sample: u16,
	compression: u16,
	predictor: u16,
	sample_format: u16,
	tile_width: Option<u32>,
	tile_length: Option<u32>,
	tile_offsets: Vec<u32>,
	tile_counts: Vec<u32>,
	strip_offsets: Vec<u32>,
	strip_counts: Vec<u32>,
	rows_per_strip: Option<u32>,
	pixel_scale: Option<[f64; 3]>,
	tiepoint: Option<[f64; 6]>,
	nodata: Option<f32>,
}

fn parse_ifd(bytes: &[u8], ifd_offset: usize, le: bool) -> Result<ParsedIfd, String> {
	let entry_count = usize::from(read_u16(bytes, ifd_offset, le)?);
	let mut ifd = ParsedIfd {
		width: None,
		height: None,
		bits_per_sample: 32,
		compression: 1,
		predictor: 1,
		sample_format: 3,
		tile_width: None,
		tile_length: None,
		tile_offsets: Vec::new(),
		tile_counts: Vec::new(),
		strip_offsets: Vec::new(),
		strip_counts: Vec::new(),
		rows_per_strip: None,
		pixel_scale: None,
		tiepoint: None,
		nodata: None,
	};

	for idx in 0..entry_count {
		let base = ifd_offset + 2 + idx * 12;
		let tag = read_u16(bytes, base, le)?;
		let typ = read_u16(bytes, base + 2, le)?;
		let count = read_u32(bytes, base + 4, le)? as usize;

		match tag {
			256 => ifd.width = Some(read_tag_u32(bytes, base + 8, typ, le)?),
			257 => ifd.height = Some(read_tag_u32(bytes, base + 8, typ, le)?),
			258 => ifd.bits_per_sample = read_tag_u16(bytes, base + 8, typ, le)?,
			259 => ifd.compression = read_tag_u16(bytes, base + 8, typ, le)?,
			273 => ifd.strip_offsets = read_tag_u32_vec(bytes, base + 8, typ, count, le)?,
			278 => ifd.rows_per_strip = Some(read_tag_u32(bytes, base + 8, typ, le)?),
			279 => ifd.strip_counts = read_tag_u32_vec(bytes, base + 8, typ, count, le)?,
			317 => ifd.predictor = read_tag_u16(bytes, base + 8, typ, le)?,
			322 => ifd.tile_width = Some(read_tag_u32(bytes, base + 8, typ, le)?),
			323 => ifd.tile_length = Some(read_tag_u32(bytes, base + 8, typ, le)?),
			324 => ifd.tile_offsets = read_tag_u32_vec(bytes, base + 8, typ, count, le)?,
			325 => ifd.tile_counts = read_tag_u32_vec(bytes, base + 8, typ, count, le)?,
			339 => ifd.sample_format = read_tag_u16(bytes, base + 8, typ, le)?,
			33550 => {
				let vals = read_tag_f64_vec(bytes, base + 8, typ, count, le)?;
				if vals.len() >= 2 {
					ifd.pixel_scale = Some([vals[0], vals[1], *vals.get(2).unwrap_or(&0.0)]);
				}
			}
			33922 => {
				let vals = read_tag_f64_vec(bytes, base + 8, typ, count, le)?;
				if vals.len() >= 6 {
					ifd.tiepoint = Some([vals[0], vals[1], vals[2], vals[3], vals[4], vals[5]]);
				}
			}
			42113 => {
				if let Ok(text) = read_tag_ascii(bytes, base + 8, count, le) {
					ifd.nodata = text.trim().parse::<f32>().ok();
				}
			}
			_ => {}
		}
	}

	Ok(ifd)
}

#[expect(
	clippy::too_many_arguments,
	reason = "internal GeoTIFF tile decoder carries parsed IFD dimensions directly"
)]
fn decode_tiled_samples(
	bytes: &[u8],
	ifd: &ParsedIfd,
	width: u32,
	height: u32,
	tw: u32,
	th: u32,
	le: bool,
	samples: &mut [f32],
) -> Result<(), String> {
	if ifd.tile_offsets.len() != ifd.tile_counts.len() {
		return Err("GeoTIFF tile offsets and byte counts differ in length".to_owned());
	}

	let tiles_across = width.div_ceil(tw);

	for (tile_idx, (&offset, &byte_count)) in ifd
		.tile_offsets
		.iter()
		.zip(ifd.tile_counts.iter())
		.enumerate()
	{
		let start = offset as usize;
		let end = start
			.checked_add(byte_count as usize)
			.ok_or_else(|| "GeoTIFF tile offset overflow".to_owned())?;
		let raw = bytes
			.get(start..end)
			.ok_or_else(|| "GeoTIFF tile out of bounds".to_owned())?;

		let mut decoded = decompress(raw, ifd.compression)?;
		let expected_len = (tw as usize) * (th as usize) * 4;

		if decoded.len() < expected_len {
			return Err(format!(
				"GeoTIFF tile {tile_idx} decoded to {} bytes, expected at least {expected_len}",
				decoded.len()
			));
		}

		let tile_floats = decode_f32_block(
			&mut decoded[..expected_len],
			tw as usize,
			th as usize,
			ifd.predictor,
			le,
		)?;
		let tx = (tile_idx as u32) % tiles_across;
		let ty = (tile_idx as u32) / tiles_across;
		let x_base = tx * tw;
		let y_base = ty * th;
		let copy_w = tw.min(width.saturating_sub(x_base)) as usize;
		let copy_h = th.min(height.saturating_sub(y_base)) as usize;

		for row in 0..copy_h {
			let dst_start = ((y_base + row as u32) * width + x_base) as usize;
			let src_start = row * (tw as usize);
			samples[dst_start..dst_start + copy_w]
				.copy_from_slice(&tile_floats[src_start..src_start + copy_w]);
		}
	}

	Ok(())
}

fn decode_stripped_samples(
	bytes: &[u8],
	ifd: &ParsedIfd,
	width: u32,
	height: u32,
	le: bool,
	samples: &mut [f32],
) -> Result<(), String> {
	if ifd.strip_offsets.len() != ifd.strip_counts.len() {
		return Err("GeoTIFF strip offsets and byte counts differ in length".to_owned());
	}

	let rps = ifd.rows_per_strip.unwrap_or(height);

	for (strip_idx, (&offset, &byte_count)) in ifd
		.strip_offsets
		.iter()
		.zip(ifd.strip_counts.iter())
		.enumerate()
	{
		let y_base = (strip_idx as u32) * rps;
		let strip_h = rps.min(height.saturating_sub(y_base)) as usize;
		let start = offset as usize;
		let end = start
			.checked_add(byte_count as usize)
			.ok_or_else(|| "GeoTIFF strip offset overflow".to_owned())?;
		let raw = bytes
			.get(start..end)
			.ok_or_else(|| "GeoTIFF strip out of bounds".to_owned())?;

		let mut decoded = decompress(raw, ifd.compression)?;
		let expected_len = (width as usize) * strip_h * 4;

		if decoded.len() < expected_len {
			return Err(format!(
				"GeoTIFF strip {strip_idx} decoded to {} bytes, expected at least {expected_len}",
				decoded.len()
			));
		}

		let strip_floats = decode_f32_block(
			&mut decoded[..expected_len],
			width as usize,
			strip_h,
			ifd.predictor,
			le,
		)?;
		let dst_start = (y_base * width) as usize;
		samples[dst_start..dst_start + strip_floats.len()].copy_from_slice(&strip_floats);
	}

	Ok(())
}

fn decompress(raw: &[u8], compression: u16) -> Result<Vec<u8>, String> {
	match compression {
		1 => Ok(raw.to_vec()),
		8 | 32946 => {
			let mut decoder = ZlibDecoder::new(raw);
			let mut out = Vec::new();
			decoder
				.read_to_end(&mut out)
				.map_err(|error| format!("GeoTIFF Deflate decompression failed: {error}"))?;
			Ok(out)
		}
		other => Err(format!("unsupported GeoTIFF compression {other}")),
	}
}

fn decode_f32_block(
	bytes: &mut [u8],
	width: usize,
	height: usize,
	predictor: u16,
	le: bool,
) -> Result<Vec<f32>, String> {
	let mut out = Vec::with_capacity(width * height);
	let row_bytes = width * 4;

	match predictor {
		1 => {
			for &arr in bytes.as_chunks::<4>().0 {
				let val = if le {
					f32::from_le_bytes(arr)
				} else {
					f32::from_be_bytes(arr)
				};
				out.push(val);
			}
		}
		3 => {
			// TIFF Technical Note 3 floating-point horizontal differencing predictor:
			// each row stores 4 byte-planes (MSB to LSB) horizontally differenced.
			for row in bytes.chunks_exact_mut(row_bytes) {
				for i in 1..row_bytes {
					row[i] = row[i].wrapping_add(row[i - 1]);
				}

				for x in 0..width {
					let arr = [
						row[x],
						row[width + x],
						row[2 * width + x],
						row[3 * width + x],
					];
					out.push(f32::from_be_bytes(arr));
				}
			}
		}
		other => return Err(format!("unsupported GeoTIFF predictor {other}")),
	}

	Ok(out)
}

fn read_u16(bytes: &[u8], offset: usize, le: bool) -> Result<u16, String> {
	let slice = bytes
		.get(offset..offset + 2)
		.ok_or_else(|| "unexpected EOF reading TIFF u16".to_owned())?;
	let arr = [slice[0], slice[1]];
	Ok(if le {
		u16::from_le_bytes(arr)
	} else {
		u16::from_be_bytes(arr)
	})
}

fn read_u32(bytes: &[u8], offset: usize, le: bool) -> Result<u32, String> {
	let slice = bytes
		.get(offset..offset + 4)
		.ok_or_else(|| "unexpected EOF reading TIFF u32".to_owned())?;
	let arr = [slice[0], slice[1], slice[2], slice[3]];
	Ok(if le {
		u32::from_le_bytes(arr)
	} else {
		u32::from_be_bytes(arr)
	})
}

fn read_f64(bytes: &[u8], offset: usize, le: bool) -> Result<f64, String> {
	let slice = bytes
		.get(offset..offset + 8)
		.ok_or_else(|| "unexpected EOF reading TIFF f64".to_owned())?;
	let arr = [
		slice[0], slice[1], slice[2], slice[3], slice[4], slice[5], slice[6], slice[7],
	];
	Ok(if le {
		f64::from_le_bytes(arr)
	} else {
		f64::from_be_bytes(arr)
	})
}

fn read_tag_u16(bytes: &[u8], value_offset: usize, typ: u16, le: bool) -> Result<u16, String> {
	match typ {
		3 => read_u16(bytes, value_offset, le),
		4 => {
			u16::try_from(read_u32(bytes, value_offset, le)?)
				.map_err(|_| "TIFF u32 overflows u16".to_owned())
		}
		_ => Err(format!("unexpected TIFF type {typ} for u16 tag")),
	}
}

fn read_tag_u32(bytes: &[u8], value_offset: usize, typ: u16, le: bool) -> Result<u32, String> {
	match typ {
		3 => Ok(u32::from(read_u16(bytes, value_offset, le)?)),
		4 => read_u32(bytes, value_offset, le),
		_ => Err(format!("unexpected TIFF type {typ} for u32 tag")),
	}
}

fn read_tag_u32_vec(
	bytes: &[u8],
	value_offset: usize,
	typ: u16,
	count: usize,
	le: bool,
) -> Result<Vec<u32>, String> {
	let elem_size = match typ {
		3 => 2,
		4 => 4,
		_ => return Err(format!("unexpected TIFF type {typ} for u32 array")),
	};

	let start = if count * elem_size <= 4 {
		value_offset
	} else {
		read_u32(bytes, value_offset, le)? as usize
	};

	let mut out = Vec::with_capacity(count);

	for i in 0..count {
		let off = start + i * elem_size;
		let val = match typ {
			3 => u32::from(read_u16(bytes, off, le)?),
			4 => read_u32(bytes, off, le)?,
			_ => unreachable!(),
		};
		out.push(val);
	}

	Ok(out)
}

fn read_tag_f64_vec(
	bytes: &[u8],
	value_offset: usize,
	typ: u16,
	count: usize,
	le: bool,
) -> Result<Vec<f64>, String> {
	if typ != 12 {
		return Err(format!("unexpected TIFF type {typ} for f64 array"));
	}

	let start = read_u32(bytes, value_offset, le)? as usize;
	let mut out = Vec::with_capacity(count);

	for i in 0..count {
		out.push(read_f64(bytes, start + i * 8, le)?);
	}

	Ok(out)
}

fn read_tag_ascii(
	bytes: &[u8],
	value_offset: usize,
	count: usize,
	le: bool,
) -> Result<String, String> {
	let start = if count <= 4 {
		value_offset
	} else {
		read_u32(bytes, value_offset, le)? as usize
	};
	let slice = bytes
		.get(start..start + count)
		.ok_or_else(|| "GeoTIFF ASCII tag out of bounds".to_owned())?;
	let trimmed = slice.split(|&b| b == 0).next().unwrap_or(slice);
	Ok(String::from_utf8_lossy(trimmed).into_owned())
}
