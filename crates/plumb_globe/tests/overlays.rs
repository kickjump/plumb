//! Deterministic overlay rendering and picking on synthetic Earth textures.

#![cfg(not(target_arch = "wasm32"))]

#[path = "../examples/support/mod.rs"]
mod support;

use glam::DVec2;
use plumb_globe::Camera;
use plumb_globe::Dot;
use plumb_globe::EQUATORIAL_RADIUS;
use plumb_globe::Globe;
use plumb_globe::Insets;
use plumb_globe::OverlayKind;
use plumb_globe::Path;
use plumb_globe::PathPoint;
use plumb_globe::Position;
use plumb_globe::RgbaImage;
use plumb_globe::Ring;
use plumb_globe::StrokeStyle;
use plumb_globe::TextureSet;
use plumb_globe::Viewpoint;
use support::FORMAT;
use support::Gpu;
use support::Target;

const SIZE: u32 = 512;
const CENTRE: Position = Position::new(0.0, 0.0, 0.0);
const STYLE: StrokeStyle = StrokeStyle {
	core: [255, 0, 231, 255],
	casing: [13, 10, 18, 255],
	width: 4.0,
	casing_width: 1.0,
};

fn globe(gpu: &Gpu) -> Globe {
	let pixel = |bytes| {
		RgbaImage {
			width: 1,
			height: 1,
			bytes,
		}
	};
	let textures = TextureSet::from_rgba8(
		&gpu.device,
		&gpu.queue,
		pixel(&[120, 120, 120, 255]),
		pixel(&[0, 0, 0, 255]),
		pixel(&[128, 128, 0, 255]),
	)
	.unwrap();
	let camera = Camera::new(
		Viewpoint::nadir(Position::new(0.0, 0.0, 4_000_000.0)),
		SIZE,
		SIZE,
	);
	Globe::new(
		&gpu.device,
		&gpu.queue,
		FORMAT,
		camera,
		1_710_946_800.0,
		&textures,
	)
}

fn render(gpu: &Gpu, globe: &mut Globe, target: &Target) -> image::RgbaImage {
	globe.draw(&target.view);
	target.read(gpu).unwrap()
}

fn has_stroke(image: &image::RgbaImage, point: DVec2) -> bool {
	let [red, green, blue, _] = image.get_pixel(point.x as u32, point.y as u32).0;
	red > 220 && green < 35 && blue > 190
}

#[test]
fn draws_and_picks_only_visible_revealed_geometry() {
	let Some(gpu) = pollster::block_on(Gpu::request()).unwrap() else {
		eprintln!("skipping globe overlay test: no adapter");
		return;
	};
	eprintln!(
		"testing overlay pixels on {} ({:?})",
		gpu.info.name, gpu.info.backend
	);
	let mut globe = globe(&gpu);
	let target = Target::new(&gpu.device, SIZE, SIZE);
	let baseline = render(&gpu, &mut globe, &target);
	let longitudes = |lon| Position::new(0.0, lon, 0.0);
	let hidden = [longitudes(172.0), longitudes(-170.0)].map(PathPoint::from);
	globe.set_path(
		1,
		Path {
			style: STYLE,
			..Path::new(&hidden)
		},
	);
	assert_eq!(render(&gpu, &mut globe, &target), baseline);

	let points = [longitudes(-10.0), longitudes(0.0), longitudes(10.0)].map(PathPoint::from);
	globe.set_path(
		2,
		Path {
			style: STYLE,
			..Path::new(&points)
		},
	);
	let control = points.map(|point| globe.camera().project(point.position).unwrap());
	let full = render(&gpu, &mut globe, &target);
	for point in control {
		assert!(has_stroke(&full, point), "missing path vertex at {point}");
	}
	assert_eq!(globe.pick_overlay(control[0], 2.0).unwrap().id, 2);
	assert!(globe.pick_overlay(DVec2::new(3.0, 3.0), 5.0).is_none());
	assert!(globe.set_path_reveal(2, 0.5));
	let half = render(&gpu, &mut globe, &target);
	assert!(has_stroke(&half, control[0]));
	assert!(has_stroke(&half, control[1]));
	assert!(!has_stroke(&half, control[2]));
	assert!(globe.pick_overlay(control[2], 3.0).is_none());

	assert!(globe.remove_overlay(2));
	globe.set_ring(
		3,
		Ring {
			centre: CENTRE,
			radius: 500_000.0,
			style: STYLE,
			dash: None,
		},
	);
	globe.set_dot(
		4,
		Dot {
			position: CENTRE,
			style: STYLE,
		},
	);
	let rendered = render(&gpu, &mut globe, &target);
	let expected = longitudes((500_000.0 / EQUATORIAL_RADIUS).to_degrees());
	let east = globe.camera().project(expected).unwrap();
	assert!(has_stroke(&rendered, east));
	assert!(!has_stroke(&rendered, east + DVec2::new(5.0, 0.0)));
	assert!(!has_stroke(&rendered, east - DVec2::new(5.0, 0.0)));
	let ring = globe.pick_overlay(east, 1.0).unwrap();
	assert_eq!((ring.id, ring.kind), (3, OverlayKind::Ring));
	let dot = globe.pick_overlay(control[1], 1.0).unwrap();
	assert_eq!((dot.id, dot.kind), (4, OverlayKind::Dot));
}

#[test]
fn padded_flight_and_fit_agree_with_projection() {
	let mut camera = Camera::new(
		Viewpoint::nadir(Position::new(0.0, 0.0, 4_000_000.0)),
		800,
		600,
	);
	camera.set_insets(Insets {
		left: 200.0,
		bottom: 120.0,
		..Insets::default()
	});
	let padded_centre = DVec2::new(500.0, 240.0);
	let target = Position::new(25.0, -95.0, 4_000_000.0);
	camera.fly_to(Viewpoint::nadir(target), 0.5);
	camera.advance(0.5);
	let ground = Position::new(target.latitude, target.longitude, 0.0);
	assert!(camera.project(ground).unwrap().distance(padded_centre) < 1e-8);
	let picked = camera.unproject(padded_centre).unwrap();
	assert!(picked.to_ecef().distance(ground.to_ecef()) < 1e-5);
	let points = [
		Position::new(25.0, -101.0, 5_000.0),
		Position::new(26.0, -91.0, 160_000.0),
	];
	assert!(camera.frame_positions(&points, 0.0));
	for p in points {
		let pixel = camera.project(p).unwrap();
		assert!((200.0..800.0).contains(&pixel.x) && (0.0..480.0).contains(&pixel.y));
	}
	assert!(!camera.frame_positions(&[], 0.0));
}
