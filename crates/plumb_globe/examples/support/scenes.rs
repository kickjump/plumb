use plumb_globe::Globe;
use plumb_globe::Path;
use plumb_globe::PathPoint;
use plumb_globe::Position;
use plumb_globe::Viewpoint;
use plumb_globe::sun_direction;

use crate::overlays;

pub fn add(globe: &mut Globe, name: &str, utc: f64) -> Result<(), String> {
	match name {
		"ascent" => {
			globe.set_path(10, overlays::ascent(1.0));
			globe.set_dot(1, overlays::mark(overlays::ANCHORS[0]));
		}
		"orbit" => {
			globe.set_path(1, overlays::ground_track(&overlays::orbit(0.0)));
			globe.set_path(
				2,
				Path {
					style: overlays::stroke([160, 222, 255, 255], 3.5, 1.5),
					..Path::new(&overlays::orbit(950_000.0))
				},
			);
		}
		"ring" => {
			let sun = sun_direction(utc);
			let longitude = sun.y.atan2(sun.x).to_degrees() + 90.0;
			let centre = Position::new(0.0, longitude, 0.0);
			globe.set_ring(1, overlays::range(centre));
			globe.set_dot(2, overlays::mark(centre));
		}
		"glint" => {
			let sun = sun_direction(utc);
			let lat = sun.z.asin().to_degrees();
			let lon = sun.y.atan2(sun.x).to_degrees();
			let points = [
				PathPoint::from(Position::new(lat - 0.7, lon - 13.0, 0.0)),
				PathPoint::from(Position::new(lat + 0.5, lon - 2.0, 0.0)),
				PathPoint::from(Position::new(lat - 0.5, lon + 13.0, 0.0)),
			];
			globe.set_path(
				1,
				Path {
					style: overlays::stroke([121, 235, 205, 255], 3.5, 1.5),
					..Path::new(&points)
				},
			);
		}
		"stress" => stress(globe),
		_ => return Err(format!("unknown overlay scene: {name}")),
	}
	Ok(())
}

fn stress(globe: &mut Globe) {
	for track in 0..10 {
		let points: Vec<_> = (0..1000)
			.map(|i| {
				let progress = f64::from(i) / 999.0;
				let lat = f64::from(track) * 7.0 - 31.5
					+ 5.0 * (progress * 16.0 + f64::from(track)).sin();
				let lon = -120.0 + 240.0 * progress;
				PathPoint::from(Position::new(lat, lon, 150_000.0))
			})
			.collect();
		globe.set_path(track, Path::new(&points));
	}

	for dot in 0..200 {
		let lat = -38.0 + f64::from(dot / 20) * 8.0;
		let lon = -63.0 + f64::from(dot % 20) * 6.5;
		globe.set_dot(100 + dot, overlays::mark(Position::new(lat, lon, 0.0)));
	}
}

pub fn step(view: Viewpoint, frame: u32) -> Viewpoint {
	let mut view = view;
	view.position.longitude += 12.0 * (f64::from(frame) * 0.028).sin();
	view.position.latitude += 6.0 * (f64::from(frame) * 0.039).sin();
	view
}
