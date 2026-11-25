use std::path::Path;
use std::process::Command;

use image::ImageFormat;
use image::codecs::jpeg::JpegEncoder;
use reqwest::Url;
use sha2::Digest;
use sha2::Sha256;

use super::GroundCollection;
use super::bounds;
use super::provider::Scene;
use crate::ground_wire::GroundCapture;
use crate::ground_wire::GroundImage;
use crate::ground_wire::MAX_OVERVIEW_EDGE;
use crate::ground_wire::MAX_PHOTO_EDGE;
use crate::http_client::ATLAS_USER_AGENT;
use crate::types::BBox;

pub(super) type PhotoFiles = Vec<(GroundImage, Vec<u8>)>;

const MASK_EDGE: u32 = 256;

type Cutout = (GroundImage, Vec<u8>, Option<f32>);

pub(super) fn prepare(
	scene: &Scene,
	request: &GroundCollection,
) -> Result<Option<(GroundCapture, PhotoFiles)>, String> {
	let directory = tempfile::tempdir().map_err(|error| error.to_string())?;
	let dir = directory.path();
	let Some((detail, jpeg, cloud_percent)) =
		photograph(scene, request.detail, MAX_PHOTO_EDGE, dir)?
	else {
		return Ok(None);
	};
	let mut images = vec![(detail.clone(), jpeg)];
	let (overview, overview_cloud_percent) = if let Some(bbox) = request.overview {
		let Some((image, jpeg, cloud)) = photograph(scene, bbox, MAX_OVERVIEW_EDGE, dir)? else {
			return Ok(None);
		};
		images.push((image.clone(), jpeg));
		(Some(image), cloud)
	} else {
		(None, None)
	};
	let source = scene.source.record();
	let capture = GroundCapture {
		scene: scene.id.clone(),
		source: source.name,
		licence: source.licence,
		credit: scene.source.credit(scene.acquired),
		captured: scene.acquired.timestamp(),
		date_only: scene.cloud_mask.is_none(),
		native_metres: scene.native_metres,
		cloud_percent,
		overview_cloud_percent,
		detail,
		overview,
	};
	if !capture.valid() {
		return Err("cut-out exceeds the photo delivery budget".to_owned());
	}
	Ok(Some((capture, images)))
}

fn photograph(
	scene: &Scene,
	bbox: BBox,
	max_edge: u32,
	directory: &Path,
) -> Result<Option<Cutout>, String> {
	let [width_m, height_m] = metres(bbox);
	let spacing = (width_m.max(height_m) / f64::from(max_edge)).max(f64::from(scene.native_metres));
	let size = [width_m, height_m]
		.map(|length| (length / spacing).ceil().clamp(1.0, f64::from(max_edge)) as u32);
	let rgb = warp(&scene.rgb, bbox, size, directory, true)?.into_rgba8();
	if rgb.pixels().any(|pixel| pixel[3] < 255) {
		return Ok(None);
	}
	let cloud = scene
		.cloud_mask
		.as_ref()
		.map(|mask| cloud_percent(mask, bbox, directory))
		.transpose()?
		.flatten();
	if scene.cloud_mask.is_some() && cloud.is_none() {
		return Ok(None);
	}
	let rgb = image::DynamicImage::ImageRgba8(rgb).into_rgb8();
	let mut jpeg = Vec::new();
	JpegEncoder::new_with_quality(&mut jpeg, 87)
		.encode_image(&rgb)
		.map_err(|error| error.to_string())?;
	let image = GroundImage {
		digest: hex::encode(Sha256::digest(&jpeg)),
		bounds: bounds(bbox),
		size,
		bytes: jpeg.len() as u32,
		metres_per_pixel: spacing as f32,
	};
	Ok(Some((image, jpeg, cloud)))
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
