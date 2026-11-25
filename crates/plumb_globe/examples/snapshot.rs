//! Renders a PNG or measures steady-state offscreen throughput on a native GPU.

#[cfg(not(target_arch = "wasm32"))]
mod support;

#[cfg(not(target_arch = "wasm32"))]
#[path = "support/gibs.rs"]
mod gibs;

#[cfg(not(target_arch = "wasm32"))]
#[path = "support/overlays.rs"]
mod overlays;

#[cfg(not(target_arch = "wasm32"))]
#[path = "support/scenes.rs"]
mod scenes;

#[cfg(not(target_arch = "wasm32"))]
mod native {
	use std::error::Error;
	use std::fs;
	use std::path::Path;
	use std::process::Command;
	use std::time::Instant;

	use plumb_globe::Camera;
	use plumb_globe::Globe;
	use plumb_globe::GroundCapture;
	use plumb_globe::GroundImage;
	use plumb_globe::GroundLighting;
	use plumb_globe::PlaceStyle;
	use plumb_globe::PlaceTileData;
	use plumb_globe::Position;
	use plumb_globe::Quality;
	use plumb_globe::RgbaImage;
	use plumb_globe::TextureSet;
	use plumb_globe::Viewpoint;
	use plumb_globe::ground_catalogue_url;
	use plumb_globe::ground_jpeg_size;
	use plumb_globe::preferred_ground_capture;
	use time::OffsetDateTime;
	use time::format_description::well_known::Rfc3339;

	use crate::scenes;
	use crate::support::FORMAT;
	use crate::support::Gpu;
	use crate::support::Target;

	const USAGE: &str = "snapshot <output.png|bench> <latitude> <longitude> <altitude-km> <RFC3339> <width> <height> <low|high> [heading-deg [tilt-deg [vertical-fov-deg]]] [--scene=ascent|orbit|ring|glint|stress] [--imagery] [--atlas=URL] [--capture-at=RFC3339] [--mosaic] [--computed-shadows] [--no-ground] [--sketch]";
	const FRAMES: u32 = 240;

	pub fn run() -> Result<(), Box<dyn Error>> {
		let options = arguments();
		let args = &options.positional;

		if args.len() == 1 && args[0] == "--help" {
			println!("{USAGE}");
			return Ok(());
		}

		let [
			output,
			latitude,
			longitude,
			altitude,
			utc,
			width,
			height,
			quality,
			optional @ ..,
		] = args.as_slice()
		else {
			return Err(USAGE.into());
		};

		if optional.len() > 3 {
			return Err(USAGE.into());
		}

		let value = |index, default| {
			optional
				.get(index)
				.map_or(Ok(default), |arg: &String| arg.parse::<f64>())
		};
		let viewpoint = Viewpoint {
			position: Position::new(
				latitude.parse()?,
				longitude.parse()?,
				altitude.parse::<f64>()? * 1000.0,
			),
			heading: value(0, 0.0)?,
			tilt: value(1, 0.0)?,
			field_of_view: value(2, 42.0)?,
		};
		let utc = OffsetDateTime::parse(utc, &Rfc3339)?;
		let unix_seconds = utc.unix_timestamp() as f64 + f64::from(utc.nanosecond()) * 1e-9;
		let width: u32 = width.parse()?;
		let height: u32 = height.parse()?;
		let quality = match quality.as_str() {
			"low" => Quality::Low,
			"high" => Quality::High,
			_ => return Err(USAGE.into()),
		};

		if ![
			viewpoint.position.latitude,
			viewpoint.position.longitude,
			viewpoint.position.altitude,
			viewpoint.heading,
			viewpoint.tilt,
			viewpoint.field_of_view,
		]
		.into_iter()
		.all(f64::is_finite)
			|| viewpoint.position.latitude.abs() > 90.0
			|| width == 0
			|| height == 0
		{
			return Err("invalid camera coordinates or screenshot size".into());
		}

		let gpu = pollster::block_on(Gpu::request())?.ok_or("no compatible native GPU adapter")?;
		let max_size = gpu.device.limits().max_texture_dimension_2d;

		if width > max_size || height > max_size {
			return Err(format!("screenshot exceeds adapter limit of {max_size} pixels").into());
		}

		let textures = textures(&gpu, options.atlas.is_some() && !options.no_ground)?;
		let target = Target::new(&gpu.device, width, height);
		let mut globe = Globe::new(
			&gpu.device,
			&gpu.queue,
			FORMAT,
			Camera::new(viewpoint, width, height),
			unix_seconds,
			&textures,
		);
		globe.set_star_catalogue(&stars()?)?;
		globe.set_quality(quality);
		let centre = globe
			.camera()
			.unproject(glam::DVec2::new(f64::from(width), f64::from(height)) * 0.5)
			.unwrap_or(viewpoint.position);
		load_sources(&mut globe, &options, centre, utc.unix_timestamp())?;
		render(
			output,
			&gpu,
			&target,
			&mut globe,
			(width, height, quality),
			options.scene.as_deref(),
			viewpoint,
			unix_seconds,
		)
	}

	fn load_sources(
		globe: &mut Globe,
		options: &Options,
		centre: Position,
		seconds: i64,
	) -> Result<(), Box<dyn Error>> {
		if let Some(atlas) = &options.atlas {
			if options.style == PlaceStyle::Plain && !options.no_ground {
				globe.enable_compact_imagery();
				if globe.camera().position().altitude < 160_000.0 {
					let capture_at = options
						.capture_at
						.as_deref()
						.map(|value| OffsetDateTime::parse(value, &Rfc3339))
						.transpose()?
						.map_or(seconds, OffsetDateTime::unix_timestamp);
					load_ground(globe, atlas, centre, capture_at, options.mosaic)?;
				}
			}
			if options.ground_lighting == GroundLighting::ComputedShadows {
				globe.set_ground_lighting(options.ground_lighting);
			}
			load_place(globe, atlas)?;
			if options.style == PlaceStyle::Sketch {
				globe.set_place_style(options.style);
			}
			println!("Atlas coverage: {:?}", globe.place_coverage_at(centre));
		}
		if options.imagery || options.atlas.is_some() {
			crate::gibs::load(globe, options.atlas.as_deref())?;
			println!("Centre imagery: {:?}", globe.imagery_at(centre));
		}
		Ok(())
	}

	#[allow(clippy::too_many_arguments)]
	fn render(
		output: &str,
		gpu: &Gpu,
		target: &Target,
		globe: &mut Globe,
		(width, height, quality): (u32, u32, Quality),
		scene: Option<&str>,
		viewpoint: Viewpoint,
		unix_seconds: f64,
	) -> Result<(), Box<dyn Error>> {
		println!(
			"{} ({:?}), {width}x{height}, {quality:?}",
			gpu.info.name, gpu.info.backend
		);

		if output == "bench" {
			benchmark(gpu, globe, target, scene, viewpoint, unix_seconds)?;
		} else {
			if let Some(scene) = scene {
				scenes::add(globe, scene, unix_seconds)?;
			}
			globe.draw(&target.view);
			let altitude = globe.camera().position().altitude;
			if altitude > viewpoint.position.altitude + 0.5 {
				println!(
					"Camera clearance limited altitude to {:.2} km",
					altitude / 1_000.0
				);
			}
			target.read(gpu)?.save(output)?;
		}

		Ok(())
	}

	#[derive(Default)]
	struct Options {
		positional: Vec<String>,
		scene: Option<String>,
		atlas: Option<String>,
		imagery: bool,
		no_ground: bool,
		mosaic: bool,
		style: PlaceStyle,
		ground_lighting: GroundLighting,
		capture_at: Option<String>,
	}

	fn arguments() -> Options {
		let mut options = Options::default();
		for arg in std::env::args().skip(1) {
			if let Some(name) = arg.strip_prefix("--scene=") {
				options.scene = Some(name.to_owned());
			} else if let Some(url) = arg.strip_prefix("--atlas=") {
				options.atlas = Some(url.to_owned());
			} else if let Some(value) = arg.strip_prefix("--capture-at=") {
				options.capture_at = Some(value.to_owned());
			} else {
				match arg.as_str() {
					"--imagery" => options.imagery = true,
					"--sketch" => options.style = PlaceStyle::Sketch,
					"--no-ground" => options.no_ground = true,
					"--mosaic" => options.mosaic = true,
					"--computed-shadows" => {
						options.ground_lighting = GroundLighting::ComputedShadows;
					}
					_ => options.positional.push(arg),
				}
			}
		}
		options
	}

	fn load_place(globe: &mut Globe, atlas: &str) -> Result<(), Box<dyn Error>> {
		globe.enable_places();
		let mut total = 0;
		let mut received = 0;
		for tile in globe.place_requests() {
			let result = Command::new("curl")
				.args([
					"-q",
					"-sS",
					"-L",
					"--max-time",
					"30",
					"--max-filesize",
					"8388608",
					"--user-agent",
					"map-data-client/1.0",
					"--write-out",
					"%{http_code}",
					"--",
					&tile.url(atlas),
				])
				.output()?;
			let Some((body, status)) = result.stdout.split_last_chunk::<3>() else {
				globe.finish_place_tile(tile, PlaceTileData::Failed);
				continue;
			};
			match status {
				b"200" if result.status.success() => {
					received += 1;
					total += body.len();
					if tile.is_terrain() {
						let image = image::load_from_memory(body)?.into_rgba8();
						globe.finish_place_tile(tile, PlaceTileData::Terrarium(image.as_raw()));
					} else {
						globe.finish_place_tile(tile, PlaceTileData::Features(body));
					}
				}
				b"404" => globe.finish_place_tile(tile, PlaceTileData::Unavailable),
				_ => globe.finish_place_tile(tile, PlaceTileData::Failed),
			}
		}
		println!("Place: downloaded {total} bytes across {received} tiles");
		Ok(())
	}

	fn load_ground(
		globe: &mut Globe,
		atlas: &str,
		at: Position,
		seconds: i64,
		mosaic: bool,
	) -> Result<(), Box<dyn Error>> {
		let catalogue = get_ground(&ground_catalogue_url(atlas, at, seconds), 84_000)?;
		let mut captures: Vec<GroundCapture> = serde_json::from_slice(&catalogue)?;
		captures.retain(GroundCapture::valid);
		let Some(photo) = preferred_ground_capture(&captures, at, seconds, mosaic) else {
			println!("Ground: no collected photograph here");
			return Ok(());
		};
		let load = |image: &GroundImage| -> Result<image::RgbaImage, Box<dyn Error>> {
			let url = format!(
				"{}/ground-image/{}",
				atlas.trim_end_matches('/'),
				image.digest
			);
			let bytes = get_ground(&url, image.bytes)?;
			if bytes.len() != image.bytes as usize || ground_jpeg_size(&bytes) != Some(image.size) {
				return Err("atlas photo does not match its manifest".into());
			}
			Ok(image::load_from_memory_with_format(&bytes, image::ImageFormat::Jpeg)?.into_rgba8())
		};
		let detail = load(&photo.detail)?;
		let overview = photo.overview.as_ref().map(load).transpose()?;
		let bytes = photo.detail.bytes + photo.overview.as_ref().map_or(0, |image| image.bytes);
		let texture_bytes =
			detail.as_raw().len() + overview.as_ref().map_or(0, |image| image.as_raw().len());
		globe.set_ground_photo(photo.clone(), rgba(&detail), overview.as_ref().map(rgba))?;
		println!(
			"Ground: {bytes} JPEG bytes, {texture_bytes} GPU texture bytes, {}",
			serde_json::to_string(photo)?
		);
		Ok(())
	}

	fn get_ground(url: &str, maximum: u32) -> Result<Vec<u8>, Box<dyn Error>> {
		let result = Command::new("curl")
			.args([
				"-q",
				"-fsS",
				"--max-time",
				"20",
				"--user-agent",
				"map-data-client/1.0",
				"--max-filesize",
				&maximum.to_string(),
				"--",
				url,
			])
			.output()?;
		if !result.status.success() {
			return Err("atlas photo request failed".into());
		}
		Ok(result.stdout)
	}

	fn textures(gpu: &Gpu, compact: bool) -> Result<TextureSet, Box<dyn Error>> {
		let assets =
			Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/generated/globe/standard");

		if !assets.is_dir() {
			return Err("run cargo xtask assets first".into());
		}

		let load = |name| -> Result<image::RgbaImage, image::ImageError> {
			let image = image::open(assets.join(name))?;
			Ok(if compact {
				image.resize(1024, 1024, image::imageops::FilterType::Triangle)
			} else {
				image
			}
			.into_rgba8())
		};
		let day = load("day.jpg")?;
		let night = load("night.jpg")?;
		let surface = load("surface.png")?;
		Ok(TextureSet::from_rgba8(
			&gpu.device,
			&gpu.queue,
			rgba(&day),
			rgba(&night),
			rgba(&surface),
		)?)
	}

	fn stars() -> std::io::Result<Vec<u8>> {
		let path =
			Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/generated/globe/stars.bin");
		fs::read(path)
	}

	fn rgba(image: &image::RgbaImage) -> RgbaImage<'_> {
		RgbaImage {
			width: image.width(),
			height: image.height(),
			bytes: image.as_raw(),
		}
	}

	fn benchmark(
		gpu: &Gpu,
		globe: &mut Globe,
		target: &Target,
		scene: Option<&str>,
		viewpoint: Viewpoint,
		utc: f64,
	) -> Result<(), Box<dyn Error>> {
		let mut totals = [0.0; 2];
		for repetition in 0..3 {
			for offset in 0..=usize::from(scene.is_some()) {
				let index = (offset + usize::from(scene.is_some()) * repetition) % 2;
				globe.clear_overlays();
				if let Some(scene) = scene.filter(|_| index == 1) {
					scenes::add(globe, scene, utc)?;
				}
				let draw = |globe: &mut Globe, frame| {
					if scene.is_some() {
						globe.set_viewpoint(scenes::step(viewpoint, frame));
					}
					globe.draw(&target.view);
				};
				for frame in 0..30 {
					draw(globe, frame);
				}
				gpu.device.poll(wgpu::PollType::wait_indefinitely())?;
				let start = Instant::now();
				for frame in 0..FRAMES {
					draw(globe, frame);
				}
				gpu.device.poll(wgpu::PollType::wait_indefinitely())?;
				let milliseconds = start.elapsed().as_secs_f64() * 1000.0 / f64::from(FRAMES);
				totals[index] += milliseconds;
				let label = if index == 0 { "Earth" } else { "With overlays" };
				println!("{label}: {milliseconds:.3} ms/frame over {FRAMES} frames");
			}
		}
		if scene.is_some() {
			println!(
				"Mean overlay overhead: {:.3} ms/frame",
				(totals[1] - totals[0]) / 3.0
			);
		}
		Ok(())
	}
}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
	native::run()
}

#[cfg(target_arch = "wasm32")]
fn main() {}
