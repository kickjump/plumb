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
