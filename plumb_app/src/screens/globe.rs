use plumb_engine::Finding;
use plumb_shared::case::EventTime;
use plumb_shared::case::Place;

use crate::globe::Availability;
use crate::globe::GlobeHandle;
use crate::globe::Overlay;
use crate::globe::Pin;
use crate::globe::Position;
use crate::globe::Scene;
use crate::globe::Tone;
use crate::globe::geometry;
use crate::ui::sheet::Detent;

pub(super) fn position(place: &Place) -> Position {
	Position::new(place.point.lat_deg, place.point.lon_deg, 0.0)
}

pub(super) fn ready() -> bool {
	GlobeHandle::current().is_some_and(|globe| globe.availability() == Availability::Ready)
}

pub(super) fn pin_id(index: usize) -> String {
	format!("plumb-map-pin-{index}")
}

pub(super) fn scene(
	key: String,
	time: Option<EventTime>,
	detent: Detent,
	wide_panel: bool,
	world: bool,
) -> Scene {
	Scene {
		key,
		time: time.map(|time| time.start.timestamp_millis() as f64 / 1000.0),
		pins: Vec::new(),
		positions: Vec::new(),
		overlays: Vec::new(),
		wide_panel,
		detent,
		world,
	}
}

pub(super) fn add_pin(scene: &mut Scene, place: &Place) -> [f64; 2] {
	let position = position(place);
	let overlap = scene
		.pins
		.iter()
		.filter(|pin| pin.position == position)
		.count();
	let offset = if scene.world {
		[0.0, -(overlap as f64) * 39.0]
	} else {
		[overlap as f64 * 31.0, 0.0]
	};
	scene.pins.push(Pin { position, offset });
	scene.positions.push(position);
	offset
}

pub(super) fn add_finding(scene: &mut Scene, finding: &Finding) {
	add_claim_finding(scene, finding, false);
}

pub(super) fn add_claim_finding(scene: &mut Scene, finding: &Finding, pushed: bool) {
	for mut labelled in geometry::overlays(&finding.geometry, finding.verdict) {
		if pushed && let Overlay::Path { tone, .. } = &mut labelled.overlay {
			*tone = match *tone {
				Tone::Holds => Tone::PushedHolds,
				Tone::Strained => Tone::PushedStrained,
				Tone::Breaks => Tone::PushedBreaks,
				other => other,
			};
		}
		match &labelled.overlay {
			Overlay::Dot { position, .. } => scene.positions.push(*position),
			Overlay::Ring {
				centre, radius_m, ..
			} => {
				let radius_deg = radius_m / 111_195.0;
				let lat = centre.latitude;
				let lon = centre.longitude;
				let lon_radius = radius_deg / lat.to_radians().cos().abs().max(0.01);
				scene.positions.extend([
					Position::new((lat + radius_deg).min(90.0), lon, 0.0),
					Position::new((lat - radius_deg).max(-90.0), lon, 0.0),
					Position::new(
						lat,
						(lon + lon_radius + 180.0).rem_euclid(360.0) - 180.0,
						0.0,
					),
					Position::new(
						lat,
						(lon - lon_radius + 180.0).rem_euclid(360.0) - 180.0,
						0.0,
					),
				]);
			}
			Overlay::Path {
				points,
				altitude_scale,
				..
			} => {
				scene.positions.extend(points.iter().map(|vertex| {
					let mut position = vertex.position;
					position.altitude *= altitude_scale;
					position
				}));
			}
		}
		scene.overlays.push(labelled.overlay);
	}
}

pub(super) fn present(scene: Scene) {
	if let Some(globe) = GlobeHandle::current() {
		globe.present(scene);
	}
}

pub(super) fn add_reported_paths(scene: &mut Scene, finding: &Finding) {
	for labelled in geometry::overlays(&finding.geometry, finding.verdict) {
		if let Overlay::Path {
			points,
			altitude_scale,
			..
		} = labelled.overlay
		{
			scene.overlays.push(Overlay::Path {
				points,
				altitude_scale,
				tone: crate::globe::Tone::Reported,
			});
		}
	}
}
