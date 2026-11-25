//! Renders a PNG or measures steady-state offscreen throughput on a native GPU.

#[cfg(not(target_arch = "wasm32"))]
mod support;

#[cfg(not(target_arch = "wasm32"))]
mod native {
	use std::error::Error;
	use std::fs;
	use std::path::Path;
	use std::time::Instant;

	use plumb_globe::Camera;
	use plumb_globe::Globe;
	use plumb_globe::Position;
	use plumb_globe::Quality;
	use plumb_globe::RgbaImage;
	use plumb_globe::TextureSet;
	use plumb_globe::Viewpoint;
	use time::OffsetDateTime;
	use time::format_description::well_known::Rfc3339;

	use crate::support::FORMAT;
	use crate::support::Gpu;
	use crate::support::Target;

	const USAGE: &str = "snapshot <output.png|bench> <latitude> <longitude> <altitude-km> <RFC3339> <width> <height> <low|high> [heading-deg [tilt-deg [vertical-fov-deg]]]";
	const FRAMES: u32 = 240;

	pub fn run() -> Result<(), Box<dyn Error>> {
		let args = std::env::args().skip(1).collect::<Vec<_>>();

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

		let textures = textures(&gpu)?;
		let target = Target::new(&gpu.device, width, height);
		let mut globe = Globe::new(
			&gpu.device,
			&gpu.queue,
			FORMAT,
			Camera::new(viewpoint, width, height),
			unix_seconds,
			&textures,
		);
		let catalogue =
			Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/generated/globe/stars.bin");
		globe.set_star_catalogue(&fs::read(catalogue)?)?;
		globe.set_quality(quality);
		println!(
			"{} ({:?}), {width}x{height}, {quality:?}",
			gpu.info.name, gpu.info.backend
		);

		if output == "bench" {
			benchmark(&gpu, &mut globe, &target)?;
		} else {
			globe.draw(&target.view);
			target.read(&gpu)?.save(output)?;
		}

		Ok(())
	}

	fn textures(gpu: &Gpu) -> Result<TextureSet, Box<dyn Error>> {
		let assets =
			Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/generated/globe/standard");

		if !assets.is_dir() {
			return Err("run cargo xtask assets first".into());
		}

		let day = image::open(assets.join("day.jpg"))?.into_rgba8();
		let night = image::open(assets.join("night.jpg"))?.into_rgba8();
		let surface = image::open(assets.join("surface.png"))?.into_rgba8();
		Ok(TextureSet::from_rgba8(
			&gpu.device,
			&gpu.queue,
			rgba(&day),
			rgba(&night),
			rgba(&surface),
		)?)
	}

	fn rgba(image: &image::RgbaImage) -> RgbaImage<'_> {
		RgbaImage {
			width: image.width(),
			height: image.height(),
			bytes: image.as_raw(),
		}
	}

	fn benchmark(gpu: &Gpu, globe: &mut Globe, target: &Target) -> Result<(), wgpu::PollError> {
		for _ in 0..30 {
			globe.draw(&target.view);
		}

		gpu.device.poll(wgpu::PollType::wait_indefinitely())?;
		let start = Instant::now();

		for _ in 0..FRAMES {
			globe.draw(&target.view);
		}

		gpu.device.poll(wgpu::PollType::wait_indefinitely())?;
		let milliseconds = start.elapsed().as_secs_f64() * 1000.0 / f64::from(FRAMES);
		println!("{milliseconds:.3} ms/frame over {FRAMES} frames");
		Ok(())
	}
}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
	native::run()
}

#[cfg(target_arch = "wasm32")]
fn main() {}
