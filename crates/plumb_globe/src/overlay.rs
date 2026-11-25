use glam::DVec2;

use crate::Globe;
use crate::Position;
use crate::camera::Frame;
use crate::overlay_geometry as geometry;
use crate::overlay_geometry::Sample;
use crate::overlay_screen as screen;
use crate::overlay_screen::Stroke;

/// An application-assigned identifier, shared by paths, rings and dots.
pub type OverlayId = u32;

/// One position on a path, with an optional time in seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PathPoint {
	/// The position before visual altitude exaggeration.
	pub position: Position,
	/// Elapsed or absolute seconds. Every vertex must have strictly increasing
	/// times to enable time-based reveal. Otherwise reveal uses path length.
	pub time: Option<f64>,
}

impl From<Position> for PathPoint {
	fn from(position: Position) -> Self {
		Self {
			position,
			time: None,
		}
	}
}

/// On and off lengths of a dash, measured in metres along the original path.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dash {
	/// Drawn portion of the pattern.
	pub on: f64,
	/// Gap between drawn portions.
	pub off: f64,
}

/// Screen-space fill and outline for a stroke or dot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StrokeStyle {
	/// Core colour as straight sRGB RGBA bytes.
	pub core: [u8; 4],
	/// Outline colour as straight sRGB RGBA bytes.
	pub casing: [u8; 4],
	/// Full width of the core, or diameter of a dot, in pixels.
	pub width: f32,
	/// Additional outline thickness on each side, in pixels.
	pub casing_width: f32,
}

impl Default for StrokeStyle {
	fn default() -> Self {
		Self {
			core: [139, 239, 218, 255],
			casing: [9, 16, 23, 255],
			width: 3.0,
			casing_width: 1.25,
		}
	}
}

/// A trajectory to add to the globe.
#[derive(Clone, Copy, Debug)]
pub struct Path<'a> {
	/// Vertices in drawing order.
	pub points: &'a [PathPoint],
	/// Stroke appearance.
	pub style: StrokeStyle,
	/// Dash pattern. A missing or invalid pattern draws a solid line.
	pub dash: Option<Dash>,
	/// Portion of the time span or path length to draw, clamped to 0–1.
	pub reveal: f64,
	/// Optional dot at the leading end of the reveal.
	pub head: Option<StrokeStyle>,
	/// Multiplier on altitude used for display. Use 1 for physical heights.
	pub altitude_exaggeration: f64,
}

impl<'a> Path<'a> {
	/// Creates a solid, fully revealed path at physical altitude.
	pub fn new(points: &'a [PathPoint]) -> Self {
		Self {
			points,
			style: StrokeStyle::default(),
			dash: None,
			reveal: 1.0,
			head: None,
			altitude_exaggeration: 1.0,
		}
	}
}

/// A geodesic circle on the WGS84 surface.
#[derive(Clone, Copy, Debug)]
pub struct Ring {
	/// Centre of the circle. Its altitude is ignored.
	pub centre: Position,
	/// Geodesic radius in metres, greater than zero and at most 20,000 km.
	pub radius: f64,
	/// Stroke appearance.
	pub style: StrokeStyle,
	/// Dash pattern, if any.
	pub dash: Option<Dash>,
}

/// A screen-space disc anchored to a WGS84 position.
#[derive(Clone, Copy, Debug)]
pub struct Dot {
	/// Centre of the disc in geodetic coordinates.
	pub position: Position,
	/// Fill and outline appearance.
	pub style: StrokeStyle,
}

/// The type of overlay returned by picking.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OverlayKind {
	/// An open polyline, including its head marker.
	Path,
	/// A closed geodesic circle.
	Ring,
	/// A single disc.
	Dot,
}

/// The nearest visible overlay at a screen point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OverlayHit {
	/// Identifier supplied when the overlay was set.
	pub id: OverlayId,
	/// Type of overlay.
	pub kind: OverlayKind,
	/// Distance in pixels to the visible stroke or disc, zero when inside it.
	pub distance: f64,
}

impl Globe {
	/// Inserts or replaces one path.
	pub fn set_path(&mut self, id: OverlayId, path: Path<'_>) {
		self.overlays.scene.insert(
			id,
			Item::new(
				Shape::Path {
					samples: geometry::path(path.points, path.altitude_exaggeration),
					exaggeration: path.altitude_exaggeration,
					reveal: fraction(path.reveal),
					head: path.head,
				},
				path.style,
				path.dash,
			),
		);
		self.camera.invalidate();
	}

	/// Replaces the geometry of one path, preserving its appearance and reveal.
	/// Returns false if the identifier is absent or refers to a different shape.
	pub fn set_path_points(&mut self, id: OverlayId, points: &[PathPoint]) -> bool {
		let Some(item) = self.overlays.scene.get_mut(id) else {
			return false;
		};
		let Shape::Path {
			samples,
			exaggeration,
			..
		} = &mut item.shape
		else {
			return false;
		};
		*samples = geometry::path(points, *exaggeration);
		item.dirty = true;
		self.camera.invalidate();
		true
	}

	/// Changes one path's reveal. Returns false for an absent or non-path id.
	pub fn set_path_reveal(&mut self, id: OverlayId, reveal: f64) -> bool {
		let Some(item) = self.overlays.scene.get_mut(id) else {
			return false;
		};
		let Shape::Path {
			reveal: current, ..
		} = &mut item.shape
		else {
			return false;
		};
		let reveal = fraction(reveal);
		if current.to_bits() != reveal.to_bits() {
			*current = reveal;
			item.dirty = true;
			self.camera.invalidate();
		}
		true
	}

	/// Inserts or replaces a geodesic circle.
	pub fn set_ring(&mut self, id: OverlayId, ring: Ring) {
		self.overlays.scene.insert(
			id,
			Item::new(
				Shape::Ring(geometry::ring(ring.centre, ring.radius)),
				ring.style,
				ring.dash,
			),
		);
		self.camera.invalidate();
	}

	/// Inserts or replaces a disc.
	pub fn set_dot(&mut self, id: OverlayId, dot: Dot) {
		self.overlays
			.scene
			.insert(id, Item::new(Shape::Dot(dot.position), dot.style, None));
		self.camera.invalidate();
	}

	/// Removes an overlay and returns whether it existed.
	pub fn remove_overlay(&mut self, id: OverlayId) -> bool {
		if let Ok(index) = self.overlays.scene.index(id) {
			self.overlays.scene.items.remove(index);
			self.overlays.scene.changed = true;
			self.camera.invalidate();
			return true;
		}
		false
	}

	/// Removes all paths, rings and dots.
	pub fn clear_overlays(&mut self) {
		if !self.overlays.scene.items.is_empty() {
			self.overlays.scene.items.clear();
			self.overlays.scene.changed = true;
			self.camera.invalidate();
		}
	}

	/// Picks the nearest visible overlay within the given screen-pixel radius.
	/// In a tie, the overlay with the highest id wins, matching drawing order.
	pub fn pick_overlay(&mut self, pixel: DVec2, radius: f64) -> Option<OverlayHit> {
		if !pixel.is_finite() || !radius.is_finite() || radius < 0.0 {
			return None;
		}
		let scene = &mut self.overlays.scene;
		scene.project(self.camera.frame(), self.overlays.pixel_scale);
		let mut nearest = radius;
		let mut hit = None;
		for (id, item) in &scene.items {
			for stroke in &item.strokes {
				let distance = stroke.distance(pixel);
				if distance <= nearest {
					nearest = distance;
					hit = Some(OverlayHit {
						id: *id,
						kind: item.shape.kind(),
						distance,
					});
				}
			}
		}
		hit
	}
}

fn fraction(reveal: f64) -> f64 {
	if reveal.is_nan() {
		0.0
	} else {
		reveal.clamp(0.0, 1.0)
	}
}

enum Shape {
	Path {
		samples: Vec<Sample>,
		exaggeration: f64,
		reveal: f64,
		head: Option<StrokeStyle>,
	},
	Ring(Vec<Sample>),
	Dot(Position),
}

impl Shape {
	fn kind(&self) -> OverlayKind {
		match self {
			Self::Path { .. } => OverlayKind::Path,
			Self::Ring(_) => OverlayKind::Ring,
			Self::Dot(_) => OverlayKind::Dot,
		}
	}
}

struct Item {
	shape: Shape,
	style: StrokeStyle,
	dash: Option<Dash>,
	strokes: Vec<Stroke>,
	dirty: bool,
}

impl Item {
	fn new(shape: Shape, style: StrokeStyle, dash: Option<Dash>) -> Self {
		Self {
			shape,
			style,
			dash,
			strokes: Vec::new(),
			dirty: true,
		}
	}
}

#[derive(Default)]
pub(crate) struct Scene {
	items: Vec<(OverlayId, Item)>,
	view: Option<(Frame, f64)>,
	run: Vec<screen::Knot>,
	changed: bool,
}

impl Scene {
	fn index(&self, id: OverlayId) -> Result<usize, usize> {
		self.items.binary_search_by_key(&id, |&(id, _)| id)
	}

	fn get_mut(&mut self, id: OverlayId) -> Option<&mut Item> {
		let index = self.index(id).ok()?;
		Some(&mut self.items[index].1)
	}

	fn insert(&mut self, id: OverlayId, item: Item) {
		match self.index(id) {
			Ok(index) => self.items[index].1 = item,
			Err(index) => self.items.insert(index, (id, item)),
		}
	}

	pub(crate) fn project(&mut self, frame: Frame, scale: f64) {
		let view = (frame, scale);
		let camera_changed = self.view != Some(view);
		self.view = Some(view);
		let mut projection = screen::Projection::new(frame, scale, &mut self.run);
		for (_, item) in &mut self.items {
			if !camera_changed && !item.dirty {
				continue;
			}
			item.dirty = false;
			self.changed = true;
			item.strokes.clear();
			match &item.shape {
				Shape::Path {
					samples,
					reveal,
					head,
					..
				} => {
					projection.path(
						samples,
						*reveal,
						false,
						item.style,
						item.dash,
						&mut item.strokes,
					);
					if let Some(style) = head
						&& let Some(point) = screen::head(samples, *reveal)
					{
						projection.dot(point, *style, &mut item.strokes);
					}
				}
				Shape::Ring(samples) => {
					projection.path(samples, 1.0, true, item.style, item.dash, &mut item.strokes);
				}
				Shape::Dot(position) => {
					projection.dot(geometry::position(*position), item.style, &mut item.strokes);
				}
			}
		}
	}

	pub(crate) fn collect(&mut self, strokes: &mut Vec<Stroke>) -> bool {
		if !std::mem::take(&mut self.changed) {
			return false;
		}
		strokes.clear();
		for (_, item) in &self.items {
			strokes.extend_from_slice(&item.strokes);
		}
		true
	}
}
