//! Maps the physics engine's geodetic geometry onto the globe's overlay palette.

use plumb_engine::Verdict;
use plumb_engine::geo::GeoPoint;
use plumb_engine::geo::Geometry;
use plumb_engine::geo::GeometryRole;

use super::Overlay;
use super::Position;
use super::Tone;
use super::Vertex;

/// Vertical exaggeration used to make ascents and returns legible at globe scale.
pub const FLIGHT_ALTITUDE_SCALE: u32 = 3;

/// An overlay and the original engine label for a legend or inspector.
pub struct LabelledOverlay<'a> {
	pub label: &'a str,
	pub role: GeometryRole,
	pub overlay: Overlay,
}

/// Converts positions and preserves engine elapsed time for trajectory reveal.
pub fn overlays(
	geometry: &Geometry,
	verdict: Verdict,
) -> impl Iterator<Item = LabelledOverlay<'_>> {
	let tone = match verdict {
		Verdict::Holds => Tone::Holds,
		Verdict::Strained => Tone::Strained,
		Verdict::Breaks => Tone::Breaks,
		Verdict::CantTell => Tone::Unknown,
	};
	let paths = geometry.paths.iter().map(move |path| {
		let (tone, altitude_scale) = match path.role {
			GeometryRole::Ascent | GeometryRole::Return => (tone, f64::from(FLIGHT_ALTITUDE_SCALE)),
			GeometryRole::GroundTrack => (Tone::Context, 1.0),
			_ => (tone, 1.0),
		};
		LabelledOverlay {
			label: &path.label,
			role: path.role,
			overlay: Overlay::Path {
				points: path
					.points
					.iter()
					.map(|point| {
						Vertex {
							position: position(*point),
							time: Some(point.t_s),
						}
					})
					.collect(),
				tone,
				altitude_scale,
			},
		}
	});
	let rings = geometry.rings.iter().map(move |ring| {
		LabelledOverlay {
			label: &ring.label,
			role: ring.role,
			overlay: Overlay::Ring {
				centre: Position::new(ring.center_lat_deg, ring.center_lon_deg, 0.0),
				radius_m: ring.radius_m,
				tone,
			},
		}
	});
	let points = geometry.points.iter().map(move |marker| {
		LabelledOverlay {
			label: &marker.label,
			role: marker.role,
			overlay: Overlay::Dot {
				position: position(marker.at),
				tone: if marker.role == GeometryRole::Place {
					Tone::Reported
				} else {
					tone
				},
			},
		}
	});

	paths.chain(rings).chain(points)
}

fn position(point: GeoPoint) -> Position {
	Position::new(point.lat_deg, point.lon_deg, point.alt_m)
}
