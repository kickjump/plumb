use std::io::Cursor;
use std::path::Path;
use std::process::Command;

use chrono::DateTime;
use chrono::Utc;
use image::ImageDecoder;
use image::ImageFormat;
use image::codecs::jpeg::JpegDecoder;
use image::codecs::jpeg::JpegEncoder;
use reqwest::Url;
use sha2::Digest;
use sha2::Sha256;

use super::GroundCollection;
use super::bounds;
use super::provider::Raster;
use super::provider::Scene;
use crate::ground_wire::GroundCapture;
use crate::ground_wire::GroundImage;
use crate::ground_wire::MAX_CAPTURE_BYTES;
use crate::ground_wire::MAX_OVERVIEW_EDGE;
use crate::ground_wire::MAX_PHOTO_EDGE;
use crate::http_client::ATLAS_USER_AGENT;
use crate::http_client::PoliteHttpClient;
use crate::types::BBox;

pub(super) type PhotoFiles = Vec<(GroundImage, Vec<u8>)>;

const MASK_EDGE: u32 = 256;

type Cutout = (GroundImage, Vec<u8>, Option<f32>);
pub(super) type PreparedPhoto = (GroundCapture, PhotoFiles, DateTime<Utc>);

pub(super) fn prepare(
	scene: &Scene,
	request: &GroundCollection,
) -> Result<Option<PreparedPhoto>, String> {
	let Raster::Cog { rgb, cloud_mask } = &scene.raster else {
		return Err("expected a range-readable image".to_owned());
	};
	let directory = tempfile::tempdir().map_err(|error| error.to_string())?;
	let read = |bbox, edge| {
		photograph(
			rgb,
			cloud_mask.as_ref(),
			scene.native_metres,
			bbox,
			edge,
			directory.path(),
		)
	};
	// GDAL does not expose the times of its range reads. Use the earliest time
	// at which this collection could have observed the upstream data.
	let fetched_at = Utc::now();
	let Some(detail) = read(request.detail, MAX_PHOTO_EDGE)? else {
		return Ok(None);
	};
	let overview = if let Some(bbox) = request.overview {
		let Some(overview) = read(bbox, MAX_OVERVIEW_EDGE)? else {
			return Ok(None);
		};
		Some(overview)
	} else {
		None
	};
	assemble(scene, detail, overview, fetched_at).map(Some)
}

pub(super) async fn prepare_pdok(
	http: &PoliteHttpClient,
	scene: &Scene,
	request: &GroundCollection,
	year: i32,
) -> Result<PreparedPhoto, String> {
	let (detail, mut fetched_at) = pdok_cutout(
		http,
		year,
		scene.native_metres,
		request.detail,
		MAX_PHOTO_EDGE,
		MAX_CAPTURE_BYTES,
	)
	.await?;
	let remaining = MAX_CAPTURE_BYTES - detail.1.len();
	let overview = if let Some(bbox) = request.overview {
		let (cutout, overview_fetched_at) = pdok_cutout(
			http,
			year,
			scene.native_metres,
			bbox,
			MAX_OVERVIEW_EDGE,
			remaining,
		)
		.await?;
		fetched_at = fetched_at.min(overview_fetched_at);
		Some(cutout)
	} else {
		None
	};
	assemble(scene, detail, overview, fetched_at)
}

fn assemble(
	scene: &Scene,
	detail: Cutout,
	overview: Option<Cutout>,
	fetched_at: DateTime<Utc>,
) -> Result<PreparedPhoto, String> {
	let (detail, jpeg, cloud_percent) = detail;
	let mut images = vec![(detail.clone(), jpeg)];
	let (overview, overview_cloud_percent) = if let Some((image, jpeg, cloud)) = overview {
		images.push((image.clone(), jpeg));
		(Some(image), cloud)
	} else {
		(None, None)
	};
	let source = scene.source.record();
	let (date_only, capture_through) = match &scene.raster {
		Raster::Cog { cloud_mask, .. } => (cloud_mask.is_none(), None),
		Raster::Pdok { through, .. } => (true, Some(through.timestamp())),
	};
	let capture = GroundCapture {
		scene: scene.id.clone(),
		source: source.name,
		licence: source.licence,
		credit: scene.source.credit(scene.acquired),
		captured: scene.acquired.timestamp(),
		date_only,
		capture_through,
		native_metres: scene.native_metres,
		cloud_percent,
		overview_cloud_percent,
		detail,
		overview,
	};
	if !capture.valid() {
		return Err("cut-out exceeds the photo delivery budget".to_owned());
	}
	Ok((capture, images, fetched_at))
}

fn photograph(
	rgb: &[Url],
	mask: Option<&Url>,
	native_metres: f32,
	bbox: BBox,
	max_edge: u32,
	directory: &Path,
) -> Result<Option<Cutout>, String> {
	let (size, spacing) = dimensions(bbox, native_metres, max_edge);
	let rgb = warp(rgb, bbox, size, directory, true)?.into_rgba8();
	if rgb.pixels().any(|pixel| pixel[3] < 255) {
		return Ok(None);
	}
	let cloud = mask
		.map(|mask| cloud_percent(mask, bbox, directory))
		.transpose()?
		.flatten();
	if mask.is_some() && cloud.is_none() {
		return Ok(None);
	}
	let rgb = image::DynamicImage::ImageRgba8(rgb).into_rgb8();
	let mut jpeg = Vec::new();
	JpegEncoder::new_with_quality(&mut jpeg, 87)
		.encode_image(&rgb)
		.map_err(|error| error.to_string())?;
	cutout(bbox, size, spacing, jpeg, cloud).map(Some)
}

async fn pdok_cutout(
	http: &PoliteHttpClient,
	year: i32,
	native_metres: f32,
	bbox: BBox,
	max_edge: u32,
	max_bytes: usize,
) -> Result<(Cutout, DateTime<Utc>), String> {
	let (size, spacing) = dimensions(bbox, native_metres, max_edge);
	let url = pdok_url(year, bbox, size)?;
	let jpeg_type = |response: &crate::http_client::CachedHttpResponse| {
		response
			.header("content-type")
			.is_some_and(|kind| kind.split(';').next() == Some("image/jpeg"))
	};
	let response = http
		.get_tile(url.as_str(), max_bytes, jpeg_type)
		.await
		.map_err(|error| error.to_string())?;
	if !jpeg_type(&response) {
		return Err("PDOK did not return a JPEG".to_owned());
	}
	let decoder =
		JpegDecoder::new(Cursor::new(&response.body)).map_err(|error| error.to_string())?;
	if decoder.dimensions() != (size[0], size[1]) {
		return Err("PDOK JPEG dimensions differ from the requested cut-out".to_owned());
	}
	let cutout = cutout(bbox, size, spacing, response.body, None)?;
	Ok((cutout, response.fetched_at))
}

fn pdok_url(year: i32, bbox: BBox, [width, height]: [u32; 2]) -> Result<Url, String> {
	let mut url = Url::parse("https://service.pdok.nl/hwh/luchtfotorgb/wms/v1_0")
		.map_err(|error| error.to_string())?;
	let extent = format!("{},{},{},{}", bbox.south, bbox.west, bbox.north, bbox.east);
	url.query_pairs_mut().extend_pairs([
		("SERVICE", "WMS"),
		("VERSION", "1.3.0"),
		("REQUEST", "GetMap"),
		("LAYERS", &format!("{year}_orthoHR")),
		("STYLES", ""),
		("CRS", "EPSG:4326"),
		("BBOX", &extent),
		("WIDTH", &width.to_string()),
		("HEIGHT", &height.to_string()),
		("FORMAT", "image/jpeg"),
	]);
	Ok(url)
}

fn dimensions(bbox: BBox, native_metres: f32, max_edge: u32) -> ([u32; 2], f32) {
	let metres = metres(bbox);
	let spacing = (metres[0].max(metres[1]) / f64::from(max_edge)).max(f64::from(native_metres));
	let size =
		metres.map(|length| (length / spacing).ceil().clamp(1.0, f64::from(max_edge)) as u32);
	(size, spacing as f32)
}

fn cutout(
	bbox: BBox,
	size: [u32; 2],
	spacing: f32,
	jpeg: Vec<u8>,
	cloud: Option<f32>,
) -> Result<Cutout, String> {
	let bytes = u32::try_from(jpeg.len()).map_err(|error| error.to_string())?;
	let image = GroundImage {
		digest: hex::encode(Sha256::digest(&jpeg)),
		bounds: bounds(bbox),
		size,
		bytes,
		metres_per_pixel: spacing,
	};
	Ok((image, jpeg, cloud))
}

fn cloud_percent(url: &Url, bbox: BBox, directory: &Path) -> Result<Option<f32>, String> {
	let mask = warp(
		std::slice::from_ref(url),
		bbox,
		[MASK_EDGE; 2],
		directory,
		false,
	)?
	.into_luma_alpha8();
	let mut counts = [0_u32; 2];
	for pixel in mask.pixels() {
		if pixel[1] != 0 && pixel[0] != 0 {
			counts[0] += 1;
			counts[1] += u32::from(matches!(pixel[0], 8..=10));
		}
	}
	if counts[0] == 0 {
		return Ok(None);
	}
	Ok(Some(100.0 * counts[1] as f32 / counts[0] as f32))
}

fn metres(bbox: BBox) -> [f64; 2] {
	let mid = f64::midpoint(bbox.south, bbox.north).to_radians();
	[
		(bbox.east - bbox.west) * 111_320.0 * mid.cos(),
		(bbox.north - bbox.south) * 111_132.0,
	]
}

fn warp(
	urls: &[Url],
	bbox: BBox,
	size: [u32; 2],
	directory: &Path,
	rgb: bool,
) -> Result<image::DynamicImage, String> {
	let tif = directory.join("cutout.tif");
	let png = directory.join("cutout.png");
	// The remote asset is an allowlisted COG. /vsicurl reads compressed windows,
	// and disables sidecars, cookies and range-less object downloads.
	let mut cmd = Command::new("gdalwarp");
	cmd.env_remove("GDAL_HTTP_HEADERS");
	cmd.env_remove("GDAL_HTTP_HEADER_FILE");
	cmd.args([
		"--config",
		"GDAL_HTTP_USERAGENT",
		ATLAS_USER_AGENT,
		"--config",
		"GDAL_HTTP_NETRC",
		"NO",
		"--config",
		"GDAL_DISABLE_READDIR_ON_OPEN",
		"EMPTY_DIR",
		"--config",
		"CPL_VSIL_CURL_USE_HEAD",
		"YES",
		"--config",
		"GDAL_HTTP_CONNECTTIMEOUT",
		"10",
		"--config",
		"GDAL_HTTP_TIMEOUT",
		"35",
		"--config",
		"GDAL_HTTP_MAX_RETRY",
		"0",
		"--config",
		"GDAL_HTTP_MULTIRANGE",
		"SERIAL",
		"--config",
		"GDAL_HTTP_MAX_TOTAL_CONNECTIONS",
		"1",
		"--config",
		"PROJ_NETWORK",
		"OFF",
		"-q",
		"-overwrite",
		"-of",
		"GTiff",
		"-ot",
		"Byte",
		"-t_srs",
		"EPSG:4326",
		"-te_srs",
		"EPSG:4326",
		"-te",
	])
	.args(bounds(bbox).map(|v| v.to_string()))
	.arg("-ts")
	.args(size.map(|v| v.to_string()))
	.args([
		"-r",
		if rgb { "bilinear" } else { "near" },
		"-dstalpha",
		"-wm",
		"32",
	])
	.args(urls.iter().map(|url| format!("/vsicurl/{url}")))
	.arg(&tif);
	run(&mut cmd)?;
	run(Command::new("gdal_translate")
		.args(["-q", "-of", "PNG"])
		.arg(&tif)
		.arg(&png))?;
	let bytes = std::fs::read(&png).map_err(|error| error.to_string())?;
	image::load_from_memory_with_format(&bytes, ImageFormat::Png).map_err(|error| error.to_string())
}

fn run(cmd: &mut Command) -> Result<(), String> {
	let output = cmd
		.output()
		.map_err(|error| format!("could not start GDAL: {error}"))?;
	if !output.status.success() {
		return Err(format!(
			"GDAL could not read the cut-out: {}",
			String::from_utf8_lossy(&output.stderr)
		));
	}
	Ok(())
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn pdok_address_can_only_request_a_bounded_north_up_cutout() {
		let bbox = BBox::new(4.45, 51.903, 4.513, 51.938).unwrap();
		let (size, spacing) = dimensions(bbox, 0.08, MAX_PHOTO_EDGE);
		let url = pdok_url(2026, bbox, size).unwrap();
		let params = url
			.query_pairs()
			.collect::<std::collections::BTreeMap<_, _>>();
		assert_eq!(url.host_str(), Some("service.pdok.nl"));
		assert_eq!(params["LAYERS"], "2026_orthoHR");
		assert_eq!(params["BBOX"], "51.903,4.45,51.938,4.513");
		assert_eq!(params["WIDTH"], "1536");
		assert!((2.0..3.0).contains(&spacing));
	}
}
