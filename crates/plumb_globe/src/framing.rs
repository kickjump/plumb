use glam::DVec2;
use glam::DVec3;

use crate::Position;
use crate::Viewpoint;
use crate::camera::Frame;
use crate::earth::EQUATORIAL_RADIUS;
use crate::earth::SCALE;

/// Insets from the viewport edges, in pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Insets {
	/// Pixels covered at the left.
	pub left: f64,
	/// Pixels covered at the top.
	pub top: f64,
	/// Pixels covered at the right.
	pub right: f64,
	/// Pixels covered at the bottom.
	pub bottom: f64,
}

impl Insets {
	pub(crate) fn bounds(self, viewport: DVec2) -> (DVec2, DVec2) {
		let clean = |v: f64| if v.is_finite() { v.max(0.0) } else { 0.0 };
		let mut start = DVec2::new(clean(self.left), clean(self.top));
		let mut end = DVec2::new(clean(self.right), clean(self.bottom));
		let scale = ((viewport - DVec2::ONE) / (start + end).max(DVec2::ONE)).min(DVec2::ONE);
		start *= scale;
		end *= scale;
		(start, viewport - end)
	}
}

pub(crate) fn focus(positions: &[Position], field_of_view: f64) -> Option<Viewpoint> {
	let first = scaled(*positions.first()?);
	let (mut min, mut max) = (first.normalize(), first.normalize());
	for &position in positions {
		let point = scaled(position);
		if !point.is_finite() || point == DVec3::ZERO {
			return None;
		}
		let direction = point.normalize();
		min = min.min(direction);
		max = max.max(direction);
	}
	let direction = (min + max).try_normalize().unwrap_or(first.normalize());
	let mut position = Position::from_ecef(direction * SCALE * EQUATORIAL_RADIUS)?;
	position.altitude = 0.0;
	Some(Viewpoint {
		field_of_view,
		..Viewpoint::nadir(position)
	})
}

pub(crate) fn fit(frame: &Frame, positions: &[Position], tangent: DVec2) -> f64 {
	let mut required = 1.0_f64;
	for &position in positions {
		let point = scaled(position);
		let back = -point.dot(frame.forward);
		let x = point.dot(frame.right).abs() / tangent.x;
		let y = point.dot(frame.up).abs() / tangent.y;
		required = required.max(back + x.max(y));
	}
	(required - 1.0) * EQUATORIAL_RADIUS * (frame.forward * SCALE).length() + 20.0
}

pub(crate) fn scaled(position: Position) -> DVec3 {
	position.to_ecef() / (EQUATORIAL_RADIUS * SCALE)
}
