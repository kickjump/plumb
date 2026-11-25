//! Orbit navigation and coordinate mapping, independent of the GPU.

use glam::DMat3;
use glam::DQuat;
use glam::DVec2;
use glam::DVec3;

use crate::Insets;
use crate::earth::EQUATORIAL_RADIUS;
use crate::earth::Position;
use crate::earth::SCALE;
use crate::framing;

const MIN_ALTITUDE: f64 = 20.0;
const MAX_ALTITUDE: f64 = 3_000_000_000.0;
const MIN_FIELD_OF_VIEW: f64 = 0.1;
const MAX_FIELD_OF_VIEW: f64 = 120.0;

/// The orbit camera's position and orientation.
#[derive(Clone, Copy, Debug)]
pub struct Viewpoint {
	/// The point beneath the camera, including the camera's height in metres.
	pub position: Position,
	/// Clockwise heading from north, in degrees.
	pub heading: f64,
	/// Angle from nadir, in degrees. Zero looks towards the centre of the globe.
	pub tilt: f64,
	/// Vertical field of view, in degrees.
	pub field_of_view: f64,
}

impl Viewpoint {
	/// Creates a north-up camera looking down, with a 42° vertical field of view.
	pub const fn nadir(position: Position) -> Self {
		Self {
			position,
			heading: 0.0,
			tilt: 0.0,
			field_of_view: 42.0,
		}
	}
}

/// Pointer input in viewport pixels with the origin at the upper left.
#[derive(Clone, Copy, Debug)]
pub enum Input {
	/// Start grabbing the surface at the given pixel.
	PointerDown(DVec2),
	/// Move the pointer, with elapsed seconds since its last position.
	PointerMove {
		/// New pixel.
		pixel: DVec2,
		/// Time since the previous event.
		seconds: f64,
	},
	/// Release the pointer and begin inertial motion if it was moving.
	PointerUp,
	/// Cancel the grab and any inertia.
	Cancel,
	/// Wheel zoom, expressed as a signed change to the natural log of altitude.
	Wheel {
		/// Zoom anchor.
		pixel: DVec2,
		/// Positive zooms out.
		delta: f64,
	},
	/// Pinch zoom with a moving midpoint. A spread above one zooms in.
	Pinch {
		/// Previous midpoint.
		from: DVec2,
		/// Current midpoint.
		to: DVec2,
		/// New finger separation divided by the previous separation.
		spread: f64,
	},
}

#[derive(Clone, Copy)]
struct Flight {
	start: DQuat,
	arc: DQuat,
	roll: DQuat,
	start_altitude: f64,
	end_altitude: f64,
	tilts: [f64; 2],
	fields_of_view: [f64; 2],
	elapsed: f64,
	duration: f64,
}

#[derive(Clone, Copy)]
struct Grab {
	anchor: Option<DVec3>,
	pixel: DVec2,
}

/// Stateful orbit camera. All camera and picking operations use double precision.
pub struct Camera {
	viewport: DVec2,
	insets: Insets,
	orbit: DQuat,
	scaled_altitude: f64,
	minimum_altitude: f64,
	tilt: f64,
	field_of_view: f64,
	grab: Option<Grab>,
	spin: DVec3,
	flight: Option<Flight>,
	dirty: bool,
}

impl Camera {
	/// Creates an orbit camera with a viewport in physical pixels.
	pub fn new(viewpoint: Viewpoint, width: u32, height: u32) -> Self {
		let mut camera = Self {
			viewport: viewport(width, height),
			insets: Insets::default(),
			orbit: DQuat::IDENTITY,
			scaled_altitude: MIN_ALTITUDE / EQUATORIAL_RADIUS,
			minimum_altitude: MIN_ALTITUDE,
			tilt: 0.0,
			field_of_view: 42.0,
			grab: None,
			spin: DVec3::ZERO,
			flight: None,
			dirty: true,
		};
		camera.set_viewpoint(viewpoint);
		camera
	}

	/// Replaces the viewpoint and stops active motion.
	pub fn set_viewpoint(&mut self, viewpoint: Viewpoint) {
		self.orbit = orientation(viewpoint);
		self.set_altitude(viewpoint.position.altitude);
		self.tilt = viewpoint.tilt.clamp(0.0, 89.9);
		self.field_of_view = viewpoint
			.field_of_view
			.clamp(MIN_FIELD_OF_VIEW, MAX_FIELD_OF_VIEW);
		self.grab = None;
		self.spin = DVec3::ZERO;
		self.flight = None;
		self.dirty = true;
	}

	/// Returns the Earth position below the camera, with its height.
	pub fn position(&self) -> Position {
		let mut position = surface_position(self.orbit * DVec3::Z);
		position.altitude = self.altitude();
		position
	}

	/// Changes the viewport dimensions in physical pixels.
	pub fn resize(&mut self, width: u32, height: u32) {
		let viewport = viewport(width, height);

		if self.viewport != viewport {
			self.viewport = viewport;
			if self.grab.take().is_some() {
				self.spin = DVec3::ZERO;
			}
			self.dirty = true;
		}
	}

	/// Sets the physical-pixel insets used by the camera projection and flights.
	pub fn set_insets(&mut self, insets: Insets) {
		if self.insets != insets {
			self.insets = insets;
			self.grab = None;
			self.spin = DVec3::ZERO;
			self.dirty = true;
		}
	}

	/// Fits the given positions inside the uncovered viewport and flies there.
	///
	/// Points on the far side remain occluded. Returns false for an empty or
	/// invalid set of positions.
	pub fn frame_positions(&mut self, positions: &[Position], seconds: f64) -> bool {
		let Some(mut destination) = framing::focus(positions, self.field_of_view) else {
			return false;
		};
		let preview = Self::new(destination, self.viewport.x as u32, self.viewport.y as u32);
		let frame = preview.frame();
		let (start, end) = self.insets.bounds(self.viewport);
		let tangent = frame.tangent * ((end - start) / self.viewport) * 0.85;
		destination.position.altitude = framing::fit(&frame, positions, tangent);
		self.fly_to(destination, seconds);
		true
	}

	/// Returns whether the scene has changed or the camera is still moving.
	pub fn needs_frame(&self) -> bool {
		self.dirty || self.flight.is_some() || (self.grab.is_none() && self.spin != DVec3::ZERO)
	}

	pub(crate) fn invalidate(&mut self) {
		self.dirty = true;
	}

	/// Marks the current camera state as rendered.
	pub fn mark_drawn(&mut self) {
		self.dirty = false;
	}

	/// Takes a plain input event from the host.
	pub fn input(&mut self, input: Input) {
		self.flight = None;

		match input {
			Input::PointerDown(pixel) => {
				self.spin = DVec3::ZERO;
				self.grab = Some(Grab {
					anchor: self.pick(pixel),
					pixel,
				});
			}
			Input::PointerMove { pixel, seconds } => self.drag(pixel, seconds),
			Input::PointerUp => self.grab = None,
			Input::Cancel => {
				self.grab = None;
				self.spin = DVec3::ZERO;
			}
			Input::Wheel { pixel, delta } => self.zoom(pixel, pixel, delta),
			Input::Pinch { from, to, spread } if spread.is_finite() && spread > 0.0 => {
				self.zoom(from, to, -spread.ln());
			}
			Input::Pinch { .. } => {}
		}
	}

	/// Flies along the shortest great circle between geodetic normals, gaining
	/// altitude in proportion to the angular length of the trip.
	pub fn fly_to(&mut self, destination: Viewpoint, seconds: f64) {
		if !seconds.is_finite() || seconds <= 0.0 {
			self.set_viewpoint(destination);
			return;
		}

		let start_normal = surface_position(self.orbit * DVec3::Z);
		let start_direction =
			crate::earth::direction(start_normal.latitude, start_normal.longitude);
		let end_direction = crate::earth::direction(
			destination.position.latitude,
			destination.position.longitude,
		);
		let arc = DQuat::from_rotation_arc(start_direction, end_direction);
		let end = orientation(destination);
		let start = normal_frame(self.orbit);
		let transported = arc * start;
		let roll = DQuat::from_axis_angle(DVec3::Z, relative_roll(scaled_frame(transported), end));
		self.grab = None;
		self.spin = DVec3::ZERO;
		self.flight = Some(Flight {
			start,
			arc,
			roll,
			start_altitude: self.altitude(),
			end_altitude: destination
				.position
				.altitude
				.clamp(MIN_ALTITUDE, MAX_ALTITUDE),
			tilts: [self.tilt, destination.tilt.clamp(0.0, 89.9)],
			fields_of_view: [
				self.field_of_view,
				destination
					.field_of_view
					.clamp(MIN_FIELD_OF_VIEW, MAX_FIELD_OF_VIEW),
			],
			elapsed: 0.0,
			duration: seconds,
		});
	}

	/// Advances time-based motion by the elapsed number of seconds.
	pub fn advance(&mut self, seconds: f64) {
		if !seconds.is_finite() || seconds <= 0.0 {
			return;
		}

		if let Some(mut flight) = self.flight {
			flight.elapsed += seconds;
			let t = (flight.elapsed / flight.duration).min(1.0);
			let eased = t * t * (3.0 - 2.0 * t);
			let peak = (flight.arc.to_axis_angle().1 * EQUATORIAL_RADIUS * 0.6)
				.max(flight.start_altitude)
				.max(flight.end_altitude);
			let baseline = flight.start_altitude.ln()
				+ eased * (flight.end_altitude / flight.start_altitude).ln();
			let middle = flight
				.start_altitude
				.ln()
				.midpoint(flight.end_altitude.ln());
			let arch = 4.0 * eased * (1.0 - eased);
			self.orbit = scaled_frame(DQuat::IDENTITY.slerp(flight.arc, eased) * flight.start)
				* DQuat::IDENTITY.slerp(flight.roll, eased);
			self.set_altitude((baseline + arch * (peak.ln() - middle)).exp());
			self.tilt = flight.tilts[0] + eased * (flight.tilts[1] - flight.tilts[0]);
			self.field_of_view = flight.fields_of_view[0]
				+ eased * (flight.fields_of_view[1] - flight.fields_of_view[0]);
			self.flight = (t < 1.0).then_some(flight);
			self.dirty = true;
		}

		if self.grab.is_none() && self.spin != DVec3::ZERO {
			let decay = (-5.5 * seconds).exp();
			self.orbit = (DQuat::from_scaled_axis(self.spin * ((1.0 - decay) / 5.5)) * self.orbit)
				.normalize();
			self.spin *= decay;

			let idle_speed = (0.005 * self.scaled_altitude).clamp(1e-10, 0.001);

			if self.spin.length_squared() < idle_speed * idle_speed {
				self.spin = DVec3::ZERO;
			}

			self.dirty = true;
		}
	}

	/// Projects a WGS84 position, returning `None` when occluded or outside the viewport.
	pub fn project(&self, position: Position) -> Option<DVec2> {
		let frame = self.frame();
		let point = framing::scaled(position);
		let relative = point - frame.eye;
		let depth = relative.dot(frame.forward);

		if depth <= 0.0
			|| ray_hit(frame.eye, relative.normalize())
				.is_some_and(|t| t < relative.length() - 1e-9)
		{
			return None;
		}

		let x = relative.dot(frame.right) / (depth * frame.tangent.x) + frame.offset.x;
		let y = relative.dot(frame.up) / (depth * frame.tangent.y) + frame.offset.y;

		(x.abs() <= 1.0 && y.abs() <= 1.0)
			.then_some(DVec2::new(x + 1.0, 1.0 - y) * 0.5 * self.viewport)
	}

	/// Intersects a screen pixel with the WGS84 surface.
	pub fn unproject(&self, pixel: DVec2) -> Option<Position> {
		self.pick(pixel).map(surface_position)
	}

	pub(crate) const fn viewport(&self) -> DVec2 {
		self.viewport
	}

	pub(crate) fn focus_pixel(&self) -> DVec2 {
		let (start, end) = self.view_bounds();
		(start + end) * 0.5
	}

	pub(crate) fn view_bounds(&self) -> (DVec2, DVec2) {
		self.insets.bounds(self.viewport)
	}

	pub(crate) fn frame(&self) -> Frame {
		let normal = self.orbit * DVec3::Z;
		let local = self.orbit * DQuat::from_rotation_x(self.tilt.to_radians());
		let tangent = (0.5 * self.field_of_view.to_radians()).tan();
		let (start, end) = self.insets.bounds(self.viewport);
		let offset = ((start + end) / self.viewport - DVec2::ONE) * DVec2::new(1.0, -1.0);
		Frame {
			offset,
			viewport: self.viewport,
			eye: normal * (1.0 + self.scaled_altitude),
			right: local * DVec3::X,
			up: local * DVec3::Y,
			forward: local * -DVec3::Z,
			tangent: DVec2::new(tangent * self.viewport.x / self.viewport.y, tangent),
		}
	}

	fn pick(&self, pixel: DVec2) -> Option<DVec3> {
		let frame = self.frame();
		let ray = frame.ray(pixel, self.viewport);
		Some((frame.eye + ray * ray_hit(frame.eye, ray)?).normalize())
	}

	fn altitude_scale(&self) -> f64 {
		EQUATORIAL_RADIUS * (self.orbit * DVec3::Z * SCALE).length()
	}

	fn altitude(&self) -> f64 {
		self.scaled_altitude * self.altitude_scale()
	}

	fn set_altitude(&mut self, altitude: f64) {
		self.scaled_altitude =
			altitude.clamp(self.minimum_altitude, MAX_ALTITUDE) / self.altitude_scale();
	}

	pub(crate) fn set_minimum_altitude(&mut self, metres: f64) {
		self.minimum_altitude = metres.clamp(MIN_ALTITUDE, MAX_ALTITUDE);
		if self.altitude() < self.minimum_altitude {
			self.set_altitude(self.minimum_altitude);
			self.invalidate();
		}
	}

	#[cfg(all(feature = "web", target_arch = "wasm32"))]
	pub(crate) fn minimum_altitude(&self) -> f64 {
		self.minimum_altitude
	}

	fn drag(&mut self, pixel: DVec2, seconds: f64) {
		let Some(mut grab) = self.grab else { return };
		let rotation = self.grab_rotation(grab.anchor, grab.pixel, pixel);
		self.apply(rotation);

		if seconds.is_finite() && seconds > 0.0 {
			let velocity = (rotation.to_scaled_axis() / seconds.max(0.004)).clamp_length_max(3.0);
			self.spin = self.spin.lerp(velocity, 1.0 - (-30.0 * seconds).exp());
		}

		grab.pixel = pixel;
		self.grab = Some(grab);
	}

	fn zoom(&mut self, from: DVec2, to: DVec2, delta: f64) {
		if !delta.is_finite() {
			return;
		}

		let anchor = self.pick(from);
		self.grab = None;
		self.spin = DVec3::ZERO;
		self.set_altitude(self.altitude() * delta.clamp(-2.0, 2.0).exp());
		self.apply(self.grab_rotation(anchor, from, to));
		self.dirty = true;
	}

	fn grab_rotation(&self, anchor: Option<DVec3>, from: DVec2, to: DVec2) -> DQuat {
		if let (Some(anchor), Some(current)) = (anchor, self.pick(to)) {
			let cross = current.cross(anchor);
			let dot = current.dot(anchor);

			if dot > -0.99 {
				return DQuat::from_xyzw(cross.x, cross.y, cross.z, 1.0 + dot).normalize();
			}

			return DQuat::from_rotation_arc(current, anchor);
		}

		let frame = self.frame();
		let motion = (from - to) / self.viewport * 2.0 * frame.tangent;
		let gain = self.scaled_altitude.min(1.5);
		DQuat::from_scaled_axis((frame.up * motion.x + frame.right * motion.y) * gain)
	}

	fn apply(&mut self, rotation: DQuat) {
		self.orbit = (rotation * self.orbit).normalize();
		self.dirty = true;
	}
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Frame {
	pub offset: DVec2,
	pub viewport: DVec2,
	pub eye: DVec3,
	pub right: DVec3,
	pub up: DVec3,
	pub forward: DVec3,
	pub tangent: DVec2,
}

impl Frame {
	fn ray(&self, pixel: DVec2, viewport: DVec2) -> DVec3 {
		let ndc = (2.0 * pixel / viewport - DVec2::ONE) * DVec2::new(1.0, -1.0);
		let angle = (ndc - self.offset) * self.tangent;
		(self.forward + angle.x * self.right + angle.y * self.up).normalize()
	}
}

fn viewport(width: u32, height: u32) -> DVec2 {
	DVec2::new(f64::from(width.max(1)), f64::from(height.max(1)))
}

fn ray_hit(eye: DVec3, ray: DVec3) -> Option<f64> {
	let along = -eye.dot(ray);
	let discriminant = 1.0 - eye.cross(ray).length_squared();
	(along > 0.0 && discriminant >= 0.0)
		.then(|| (eye.length_squared() - 1.0) / (along + discriminant.sqrt()))
}

fn surface_position(point: DVec3) -> Position {
	let normal = (point / SCALE).normalize();
	Position::new(
		normal.z.asin().to_degrees(),
		normal.y.atan2(normal.x).to_degrees(),
		0.0,
	)
}

fn orientation(viewpoint: Viewpoint) -> DQuat {
	let (sin_lon, cos_lon) = viewpoint.position.longitude.to_radians().sin_cos();
	let right = DVec3::new(-sin_lon, cos_lon, 0.0);
	let back = (viewpoint.position.to_ecef()
		- viewpoint.position.altitude
			* crate::earth::direction(viewpoint.position.latitude, viewpoint.position.longitude))
		/ SCALE;
	let back = back.normalize();
	DQuat::from_mat3(&DMat3::from_cols(right, back.cross(right), back))
		* DQuat::from_rotation_z(-viewpoint.heading.to_radians())
}

fn normal_frame(frame: DQuat) -> DQuat {
	reframe(frame, DVec3::ONE / SCALE)
}

fn scaled_frame(frame: DQuat) -> DQuat {
	reframe(frame, SCALE)
}

// Orbit in ellipsoid-scaled space so a rotation preserves the point under a grabbed ray.
fn reframe(frame: DQuat, scale: DVec3) -> DQuat {
	let back = (frame * DVec3::Z * scale).normalize();
	let right = (frame * DVec3::Y * scale).cross(back).normalize();
	DQuat::from_mat3(&DMat3::from_cols(right, back.cross(right), back))
}

fn relative_roll(start: DQuat, end: DQuat) -> f64 {
	let right = start.conjugate() * end * DVec3::X;
	right.y.atan2(right.x)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn flight_keeps_the_destination_height_after_local_clearance_ends() {
		let mut camera = Camera::new(
			Viewpoint::nadir(Position::new(56.797, -5.004, 4_000.0)),
			800,
			600,
		);
		camera.set_minimum_altitude(3_790.0);
		camera.fly_to(Viewpoint::nadir(Position::new(51.92, 4.48, 1_800.0)), 2.0);
		camera.advance(1.0);
		camera.set_minimum_altitude(0.0);
		camera.advance(1.0);
		assert!((camera.position().altitude - 1_800.0).abs() < 1.0);
	}
}
