//! Native GPU tests with deterministic synthetic imagery.

#![cfg(not(target_arch = "wasm32"))]

#[path = "../examples/support/mod.rs"]
mod support;

use plumb_globe::Camera;
use plumb_globe::Globe;
use plumb_globe::Position;
use plumb_globe::Quality;
use plumb_globe::RgbaImage;
use plumb_globe::TextureSet;
use plumb_globe::Viewpoint;
use plumb_globe::sun_direction;
use support::FORMAT;
use support::Gpu;
use support::Target;

const UTC: f64 = 1_710_936_000.0;
const SIZE: u32 = 256;

#[test]
fn renders_the_projected_surface_and_physical_illumination() {
	let Some(gpu) = pollster::block_on(Gpu::request()).expect("request test device") else {
		eprintln!("skipping globe GPU tests: no adapter");
		return;
	};
	eprintln!(
		"running globe GPU tests on {} ({:?})",
		gpu.info.name, gpu.info.backend
	);

	let mut coordinates = vec![255; 64 * 32 * 4];

	for (i, pixel) in coordinates.as_chunks_mut::<4>().0.iter_mut().enumerate() {
		let [red, green] = [
			if i % 64 >= 32 { 203 } else { 12 },
			if i / 64 >= 16 { 192 } else { 11 },
		];
		pixel.copy_from_slice(&[red, green, 16, 255]);
	}

	let night = pixel(&[0, 0, 0, 255]);
	let surface = pixel(&[128, 128, 0, 255]);
	let textures = TextureSet::from_rgba8(
		&gpu.device,
		&gpu.queue,
		RgbaImage {
			width: 64,
			height: 32,
			bytes: &coordinates,
		},
		night,
		surface,
	)
	.unwrap();
	let sun = sun_direction(UTC);
	let sun_longitude = sun.y.atan2(sun.x).to_degrees();
	let target = Target::new(&gpu.device, SIZE, SIZE);
	let camera = camera(sun_longitude);
	let mut globe = Globe::new(&gpu.device, &gpu.queue, FORMAT, camera, UTC, &textures);
	assert!(globe.needs_frame());
	globe.draw(&target.view);
	assert!(!globe.needs_frame());
	let rendered = target.read(&gpu).unwrap();

	for (latitude, longitude, channel) in [(25.0, 31.0, 0), (-25.0, -31.0, 1)] {
		let point = globe
			.camera()
			.project(Position::new(latitude, longitude, 0.0))
			.unwrap();
		let [red, green, _, _] = rendered.get_pixel(point.x as u32, point.y as u32).0;
		let colors = [red, green];
		assert!(
			colors[channel] > colors[1 - channel] + 45,
			"orientation: {colors:?}"
		);
	}

	let gray = pixel(&[124, 124, 124, 255]);
	let textures = TextureSet::from_rgba8(&gpu.device, &gpu.queue, gray, night, surface).unwrap();
	globe.set_textures(&textures);

	for quality in [Quality::High, Quality::Low] {
		globe.set_quality(quality);
		globe.draw(&target.view);
		let rendered = target.read(&gpu).unwrap();
		let centre = rendered.get_pixel(128, 128).0;
		let limb = rendered.get_pixel(227, 128).0;
		let shell = rendered.get_pixel(232, 128).0;
		let blueness = |color: [u8; 4]| f32::from(color[2]) / f32::from(color[0]).max(1.0);
		assert!(
			blueness(limb) > blueness(centre) + 0.10,
			"{quality:?}: centre {centre:?}, limb {limb:?}"
		);
		assert!(
			blueness(shell) > blueness(limb) + 0.15,
			"{quality:?}: limb {limb:?}, shell {shell:?}"
		);
		assert_eq!(rendered.get_pixel(0, 0).0, [0, 0, 0, 255]);
	}

	globe.set_viewpoint(Viewpoint::nadir(Position::new(
		0.0,
		sun_longitude + 90.0,
		15_000_000.0,
	)));
	globe.set_quality(Quality::High);
	globe.draw(&target.view);
	let rendered = target.read(&gpu).unwrap();
	let day = rendered.get_pixel(70, 128).0;
	let night = rendered.get_pixel(186, 128).0;
	assert!(
		day[0] > 65 && night[0] <= 2,
		"terminator: day {day:?}, night {night:?}"
	);
	let terminator = globe
		.camera()
		.project(Position::new(0.0, sun_longitude + 90.0, 0.0))
		.unwrap();
	assert!((terminator.x - 128.0).abs() < 1e-6);
}

fn camera(longitude: f64) -> Camera {
	Camera::new(
		Viewpoint::nadir(Position::new(0.0, longitude, 15_000_000.0)),
		SIZE,
		SIZE,
	)
}

const fn pixel(bytes: &[u8; 4]) -> RgbaImage<'_> {
	RgbaImage {
		width: 1,
		height: 1,
		bytes,
	}
}

#[test]
fn ocean_glint_and_limb_follow_the_lighting_geometry() {
	const EDGE: u32 = 512;

	let Some(gpu) = pollster::block_on(Gpu::request()).expect("request test device") else {
		eprintln!("skipping globe GPU tests: no adapter");
		return;
	};

	let day = pixel(&[12, 23, 43, 255]);
	let dark = pixel(&[0, 0, 0, 255]);
	let water = pixel(&[128, 128, 255, 255]);
	let textures = TextureSet::from_rgba8(&gpu.device, &gpu.queue, day, dark, water).unwrap();
	let target = Target::new(&gpu.device, EDGE, EDGE);
	let sun = sun_direction(UTC);
	let longitude = sun.y.atan2(sun.x).to_degrees();
	let latitude = sun.z.asin().to_degrees();
	let specular = Position::new(latitude, longitude, 0.0);
	let camera = Camera::new(
		Viewpoint {
			position: Position::new(latitude, longitude, 2_800_000.0),
			heading: 90.0,
			tilt: 9.0,
			field_of_view: 42.0,
		},
		EDGE,
		EDGE,
	);
	let mut globe = Globe::new(&gpu.device, &gpu.queue, FORMAT, camera, UTC, &textures);
	let predicted = globe.camera().project(specular).unwrap();

	for quality in [Quality::High, Quality::Low] {
		globe.set_quality(quality);
		globe.draw(&target.view);
		let image = target.read(&gpu).unwrap();
		let level = image.pixels().map(|pixel| pixel[0]).max().unwrap();
		let (sum, count) = image
			.enumerate_pixels()
			.filter(|(_, _, pixel)| pixel[0] == level)
			.fold((glam::DVec2::ZERO, 0), |(sum, count), (x, y, _)| {
				(
					sum + glam::DVec2::new(f64::from(x) + 0.5, f64::from(y) + 0.5),
					count + 1,
				)
			});
		let peak = sum / f64::from(count);
		assert!(
			peak.distance(predicted) <= 10.0 && level > 65,
			"{quality:?}: expected {predicted}, peak {peak} at intensity {level}",
		);
		assert!(
			level > image.get_pixel(500, 120)[0] + 25,
			"{quality:?}: glitter should fall off away from the peak",
		);
		let [red, green, blue, _] = image.get_pixel(peak.x as u32, peak.y as u32).0;
		assert!(
			red.abs_diff(green) <= 12 && green.abs_diff(blue) <= 12,
			"{quality:?}: expected a neutral glint, got {red}, {green}, {blue}",
		);
	}

	globe.set_viewpoint(Viewpoint::nadir(Position::new(
		latitude,
		longitude + 43.0,
		15_000_000.0,
	)));

	for quality in [Quality::High, Quality::Low] {
		globe.set_quality(quality);
		globe.draw(&target.view);
		let image = target.read(&gpu).unwrap();
		let ocean = image.get_pixel(256, 256).0;
		let [red, green, blue, _] = ocean.map(u32::from);
		let luma = 2126 * red + 7152 * green + 722 * blue;
		// Hold the low haze and blue water balance in the off-specular view.
		assert!(
			(370_000..=525_000).contains(&luma) && blue >= green + 11 && green >= red + 12,
			"{quality:?}: clear ocean {ocean:?}",
		);

		let earth_edge = (0..256)
			.rev()
			.find(|&x| {
				globe
					.camera()
					.unproject(glam::DVec2::new(f64::from(x) + 0.5, 256.5))
					.is_none()
			})
			.unwrap();
		let limb = (earth_edge - 4..=earth_edge).find_map(|x| {
			let [red, green, blue, _] = image.get_pixel(x, 256).0;
			(green > red.saturating_add(6) && blue > green.saturating_add(5) && green > 45)
				.then_some([red, green, blue])
		});
		assert!(
			limb.is_some(),
			"{quality:?}: expected a visible blue limb near x={earth_edge}"
		);
	}
}

#[test]
fn sirius_projects_from_j2000_and_moves_with_utc() {
	const J2000: f64 = 946_728_000.0;

	let Some(gpu) = pollster::block_on(Gpu::request()).expect("request test device") else {
		eprintln!("skipping globe GPU tests: no adapter");
		return;
	};

	let dark = pixel(&[0, 0, 0, 255]);
	let surface = pixel(&[128, 128, 0, 255]);
	let textures = TextureSet::from_rgba8(&gpu.device, &gpu.queue, dark, dark, surface).unwrap();
	let target = Target::new(&gpu.device, SIZE, SIZE);
	let camera = Camera::new(
		Viewpoint {
			position: Position::new(-10.0, 100.0, 100_000_000.0),
			heading: 108.0,
			tilt: 89.8,
			field_of_view: 55.0,
		},
		SIZE,
		SIZE,
	);
	let mut globe = Globe::new(&gpu.device, &gpu.queue, FORMAT, camera, J2000, &textures);

	// V/50 HR 2491 (Sirius), RA 06h45m08.9s, Dec −16°42′58″,
	// V = −1.46, B−V = 0. Greenwich mean sidereal time is 280.460618° at J2000.
	let ra: f64 = 101.287_083_333_333_34;
	let dec: f64 = -16.716_111_111_111_11;
	let ra_bytes = ((ra / 360.0 * 65535.0).round() as u16).to_le_bytes();
	let dec_bytes = (((dec + 90.0) / 180.0 * 65535.0).round() as u16).to_le_bytes();
	globe
		.set_star_catalogue(&[ra_bytes[0], ra_bytes[1], dec_bytes[0], dec_bytes[1], 14, 43])
		.unwrap();

	for hours in [0.0, 0.5] {
		let utc = J2000 + hours * 3600.0;
		globe.set_time(utc);
		globe.draw(&target.view);
		let image = target.read(&gpu).unwrap();
		let expected = globe
			.camera()
			.project(Position::new(
				dec,
				ra - 280.460_618 - hours * 15.041_068_6,
				1.0e15,
			))
			.unwrap();
		let (x, y, pixel) = image
			.enumerate_pixels()
			.max_by_key(|(_, _, pixel)| pixel[2])
			.unwrap();
		let observed = glam::DVec2::new(f64::from(x) + 0.5, f64::from(y) + 0.5);
		assert!(
			pixel[2] > 130 && observed.distance(expected) < 1.5,
			"Sirius: expected {expected}, observed {observed} ({pixel:?})"
		);
	}
}
