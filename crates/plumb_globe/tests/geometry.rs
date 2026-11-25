//! CPU tests for Earth geometry, solar ephemerides and camera motion.

use glam::DVec2;
use glam::DVec3;
use plumb_globe::Camera;
use plumb_globe::EQUATORIAL_RADIUS;
use plumb_globe::Input;
use plumb_globe::POLAR_RADIUS;
use plumb_globe::Position;
use plumb_globe::Viewpoint;
use plumb_globe::sun_direction;

#[test]
fn sun_agrees_with_jpl_horizons() {
	// Horizons apparent airless azimuth/elevation, Sun (10), Greenwich equator
	// (coord@399, 0° E, 0° N, 0 km). Topocentric parallax is under 0.003°.
	// https://ssd.jpl.nasa.gov/horizons/
	let observations: [(f64, f64, f64); 6] = [
		(789_540_180.0, 113.699_531_304, -19.241_188_028),
		(1_066_419_000.0, 259.644_850_527, -25.789_775_981),
		(1_302_651_420.0, 326.345_979_163, -79.366_708_728),
		(1_710_936_000.0, 85.415_286_659, 88.166_711_921),
		(1_718_884_800.0, 0.983_744_970, 66.557_615_388),
		(1_734_782_400.0, 180.985_687_754, 66.556_982_926),
	];

	for (utc, azimuth, elevation) in observations {
		let (sin_azimuth, cos_azimuth) = azimuth.to_radians().sin_cos();
		let (sin_elevation, cos_elevation) = elevation.to_radians().sin_cos();
		let expected = DVec3::new(
			sin_elevation,
			cos_elevation * sin_azimuth,
			cos_elevation * cos_azimuth,
		);
		let angle = sun_direction(utc).angle_between(expected).to_degrees();
		assert!(angle < 0.1, "UTC {utc}: {angle} degrees");
	}
}

#[test]
fn ellipsoid_matches_wgs84_and_round_trips() {
	let greenwich = Position::new(0.0, 0.0, 0.0).to_ecef();
	assert!((greenwich - DVec3::X * EQUATORIAL_RADIUS).length() < 1e-8);
	let pole = Position::new(90.0, 0.0, 0.0).to_ecef();
	assert!((pole - DVec3::Z * POLAR_RADIUS).length() < 1e-8);
	assert!((POLAR_RADIUS - 6_356_752.314_245).abs() < 1e-6);
	assert!(Position::from_ecef(DVec3::ZERO).is_none());

	for position in [
		Position::new(-89.999, 179.9, 200.0),
		Position::new(51.477, -0.001, -23.0),
		Position::new(-9.3, 160.2, 100_000_000.0),
	] {
		let result = Position::from_ecef(position.to_ecef()).unwrap();
		assert!((position.latitude - result.latitude).abs() < 1e-8);
		assert!((position.longitude - result.longitude).abs() < 1e-8);
		assert!((position.altitude - result.altitude).abs() < 1e-6);
	}
}

#[test]
fn projection_agrees_with_picking_and_hides_the_back() {
	let camera = Camera::new(
		Viewpoint::nadir(Position::new(32.0, 158.0, 12_000_000.0)),
		1200,
		800,
	);

	for pixel in [
		DVec2::new(600.0, 400.0),
		DVec2::new(490.0, 652.0),
		DVec2::new(750.7, 344.2),
	] {
		let position = camera.unproject(pixel).unwrap();
		assert!((camera.project(position).unwrap() - pixel).length() < 1e-8);
	}

	assert!(camera.project(Position::new(-32.0, -22.0, 0.0)).is_none());
	assert!(camera.unproject(DVec2::ZERO).is_none());
}

#[test]
fn drag_and_zoom_keep_the_landmark_and_inertia_settles() {
	let mut camera = Camera::new(
		Viewpoint::nadir(Position::new(52.0, -3.0, 240_000.0)),
		800,
		600,
	);
	let from = DVec2::new(506.0, 268.0);
	let to = DVec2::new(271.0, 433.0);
	let anchor = camera.unproject(from).unwrap();
	camera.input(Input::PointerDown(from));
	camera.input(Input::PointerMove {
		pixel: to,
		seconds: 0.016,
	});
	assert!((camera.project(anchor).unwrap() - to).length() < 1e-7);

	camera.input(Input::PointerUp);
	camera.advance(0.02);
	assert!((camera.project(anchor).unwrap() - to).length() > 10.0);

	camera.advance(5.0);
	camera.mark_drawn();
	assert!(!camera.needs_frame());

	let anchor = camera.unproject(to).unwrap();
	camera.input(Input::Wheel {
		pixel: to,
		delta: -0.4,
	});
	assert!((camera.project(anchor).unwrap() - to).length() < 1e-7);

	let next = DVec2::new(371.0, 310.0);
	camera.input(Input::Pinch {
		from: to,
		to: next,
		spread: 1.4,
	});
	assert!((camera.project(anchor).unwrap() - next).length() < 1e-7);
}

#[test]
fn a_one_pixel_drag_still_grabs_at_street_altitude() {
	let mut camera = Camera::new(Viewpoint::nadir(Position::new(51.48, 0.0, 35.0)), 1200, 800);
	let from = DVec2::new(501.0, 320.0);
	let to = from + DVec2::new(1.0, -1.0);
	let anchor = camera.unproject(from).unwrap();
	camera.input(Input::PointerDown(from));
	camera.input(Input::PointerMove {
		pixel: to,
		seconds: 0.016,
	});
	assert!((camera.project(anchor).unwrap() - to).length() < 1e-5);
}

#[test]
fn flight_crosses_the_antimeridian_and_gains_altitude() {
	let mut camera = Camera::new(
		Viewpoint::nadir(Position::new(40.0, 150.0, 400_000.0)),
		800,
		600,
	);
	let goal = Viewpoint {
		heading: 32.0,
		..Viewpoint::nadir(Position::new(40.0, -150.0, 400_000.0))
	};
	camera.fly_to(goal, 2.0);
	camera.advance(1.0);

	let midpoint = camera.position();
	let north_tilt = (40.0_f64.to_radians().tan() / 30.0_f64.to_radians().cos())
		.atan()
		.to_degrees();
	assert!((midpoint.latitude - north_tilt).abs() < 1e-8);
	assert!((midpoint.longitude.abs() - 180.0).abs() < 1e-8);
	assert!(midpoint.altitude > 2_000_000.0);

	camera.advance(1.0);
	let position = camera.position();
	assert!((position.latitude - goal.position.latitude).abs() < 1e-8);
	assert!((position.longitude - goal.position.longitude).abs() < 1e-8);
	assert!((position.altitude - goal.position.altitude).abs() < 1e-6);
	let direct = Camera::new(goal, 800, 600);
	let marker = Position::new(40.3, -150.4, 0.0);
	assert!((camera.project(marker).unwrap() - direct.project(marker).unwrap()).length() < 1e-8);
	camera.mark_drawn();
	assert!(!camera.needs_frame());
}
