use plumb_globe::Dash;
use plumb_globe::Dot;
use plumb_globe::Path;
use plumb_globe::PathPoint;
use plumb_globe::Position;
use plumb_globe::Ring;
use plumb_globe::StrokeStyle;

pub const STARBASE: Position = Position::new(25.997, -97.157, 0.0);
pub const ANCHORS: [Position; 3] = [
	STARBASE,
	Position::new(25.50, -88.70, 0.0),
	Position::new(29.20, -93.25, 0.0),
];
pub const ASCENT_EXAGGERATION: f64 = 1.4;
pub const ASCENT: [PathPoint; 7] = [
	vertex(STARBASE, 0.0),
	vertex(Position::new(26.02, -97.08, 5_000.0), 28.0),
	vertex(Position::new(26.08, -96.56, 42_000.0), 75.0),
	vertex(Position::new(26.17, -95.37, 105_000.0), 125.0),
	vertex(Position::new(26.25, -93.25, 187_000.0), 182.0),
	vertex(Position::new(26.22, -90.51, 245_000.0), 243.0),
	vertex(Position::new(26.10, -87.60, 275_000.0), 305.0),
];

const fn vertex(position: Position, time: f64) -> PathPoint {
	PathPoint {
		position,
		time: Some(time),
	}
}

pub const fn stroke(core: [u8; 4], width: f32, casing_width: f32) -> StrokeStyle {
	StrokeStyle {
		core,
		casing: [10, 17, 26, 255],
		width,
		casing_width,
	}
}

pub fn ascent(reveal: f64) -> Path<'static> {
	Path {
		style: stroke([121, 235, 205, 255], 4.0, 1.5),
		reveal,
		head: Some(stroke([217, 255, 241, 255], 8.0, 1.75)),
		altitude_exaggeration: ASCENT_EXAGGERATION,
		..Path::new(&ASCENT)
	}
}

pub fn orbit(altitude: f64) -> Vec<PathPoint> {
	(0..=72)
		.map(|index| {
			let angle = f64::from(index) * std::f64::consts::TAU / 72.0;
			let (sin, cos) = angle.sin_cos();
			let inclination = 48.0_f64.to_radians();
			let latitude = (sin * inclination.sin()).asin().to_degrees();
			let longitude = (sin * inclination.cos()).atan2(cos).to_degrees() - 125.0;
			PathPoint::from(Position::new(latitude, longitude, altitude))
		})
		.collect()
}

pub fn ground_track(points: &[PathPoint]) -> Path<'_> {
	Path {
		style: stroke([203, 213, 246, 255], 2.0, 1.2),
		dash: Some(Dash {
			on: 90_000.0,
			off: 72_000.0,
		}),
		..Path::new(points)
	}
}

pub fn range(centre: Position) -> Ring {
	Ring {
		centre,
		radius: 500_000.0,
		style: stroke([255, 207, 120, 255], 2.0, 1.35),
		dash: Some(Dash {
			on: 34_000.0,
			off: 22_000.0,
		}),
	}
}

pub const fn mark(position: Position) -> Dot {
	Dot {
		position,
		style: StrokeStyle {
			core: [14, 39, 45, 255],
			casing: [223, 249, 244, 255],
			width: 7.0,
			casing_width: 2.0,
		},
	}
}
