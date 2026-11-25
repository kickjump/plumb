//! The plumb bob: the brand mark and the status indicator.
//!
//! It has four parts: a **hanger** (a bar at the pivot), a **line**, a **bob**, and a **true
//! mark** (a short horizontal line with a centre notch) where a true bob would land. The reading
//! is how far the tip misses the mark.
//!
//! [`geometry`] computes every point for a verdict, a size and a lean. Nothing is drawn with a
//! rotate transform, so the bob looks the same on Windows, Linux and HarmonyOS, where transforms
//! are ignored. [`PlumbBob`] turns that geometry into `Vector` layers.
//!
//! # Two constructions
//!
//! Above 48 px the bob uses the **large** construction on a 100-unit grid, with a continuous
//! angle and a swing arc. At 48 px and below it uses the **small** construction on a 24-unit
//! grid and snaps to four fixed silhouettes, because a continuous lean is not legible that
//! small.
//!
//! # Colour
//!
//! A vector path takes one colour, so the bob is five layers, each painted with `currentColor`
//! and coloured by a token class: the swing arc and the bob in the verdict colour, the true
//! mark in `ink-3`, the hanger in `ink`, and the line and knob in `ink-2`. The tokens carry
//! both palettes, so the bob follows paper and night without being rebuilt.
//!
//! # The swing
//!
//! The arc shows the range the bob swings through. The swing itself is the Rive state machine's
//! job and is not drawn here, which is also what reduced motion shows.

use leptoskit::prelude::*;
use plumb_engine::STRAINED_FROM;
use plumb_engine::Verdict;

use super::theme::Token;
use super::theme::Tone;
use super::theme::classes;
use super::verdict;

/// Sizes above this many logical pixels use the large construction.
pub const LARGE_ABOVE: u32 = 48;

/// How much wider than the 100-unit grid the large drawing's frame is. The widest swing arc
/// leaves the grid on the right, and a vector frame clips what leaves it, so the frame is
/// extended instead of the arc being cut.
const LARGE_FRAME_WIDTH: f32 = 116.0;

/// A point on the construction's grid.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
	/// Across.
	pub x: f32,
	/// Down.
	pub y: f32,
}

impl Point {
	const fn new(x: f32, y: f32) -> Self {
		Self { x, y }
	}
}

/// A straight stroke.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Segment {
	/// Where it starts.
	pub from: Point,
	/// Where it ends.
	pub to: Point,
}

/// The uncertainty arc: a circle arc about the pivot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Arc {
	/// The start, at `angle - swing`.
	pub from: Point,
	/// The end, at `angle + swing`.
	pub to: Point,
	/// The radius about the pivot.
	pub radius: f32,
	/// The stroke width.
	pub width: f32,
	/// How opaque it is drawn: 0.3 in the large construction, 1 in the small.
	pub opacity: f32,
}

/// Which construction is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Construction {
	/// Above 48 px: 100-unit grid, continuous lean.
	Large,
	/// 48 px and below: 24-unit grid, four fixed silhouettes.
	Small,
}

impl Construction {
	/// The construction for a bob drawn `size` logical pixels wide.
	#[must_use]
	pub const fn for_size(size: u32) -> Self {
		if size > LARGE_ABOVE {
			Self::Large
		} else {
			Self::Small
		}
	}
}

/// How far the bob leans and how wide it swings, both in degrees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lean {
	/// The lean from true. Positive leans right.
	pub angle: f32,
	/// Half the width of the swing arc. Zero draws no arc.
	pub swing: f32,
}

impl Lean {
	/// The lean a verdict rests at in the large construction: Holds 0°, Strained 18°, Breaks 38°
	/// with a ±12° swing, and Can't tell 0° with a ±22° swing.
	#[must_use]
	pub const fn resting(verdict: Verdict) -> Self {
		match verdict {
			Verdict::Holds => {
				Self {
					angle: 0.0,
					swing: 0.0,
				}
			}
			Verdict::Strained => {
				Self {
					angle: 18.0,
					swing: 0.0,
				}
			}
			Verdict::Breaks => {
				Self {
					angle: 38.0,
					swing: 12.0,
				}
			}
			Verdict::CantTell => {
				Self {
					angle: 0.0,
					swing: 22.0,
				}
			}
		}
	}

	/// The lean for a margin whose utilisation (required over available) is `utilisation`.
	///
	/// - **Holds**, up to [`STRAINED_FROM`]: 0° to 7°, closer to 0° the more room there is.
	/// - **Strained**, up to 1: 10° at the Holds boundary to 28° at the Breaks boundary, with a
	///   ±4° swing.
	/// - **Breaks**, above 1: 38° with a ±12° swing.
	/// - **Can't tell**, not a number: 0° with a ±22° swing.
	#[must_use]
	pub fn from_utilisation(utilisation: f64) -> Self {
		if utilisation.is_nan() {
			return Self::resting(Verdict::CantTell);
		}
		if utilisation > 1.0 {
			return Self::resting(Verdict::Breaks);
		}
		if utilisation > STRAINED_FROM {
			let into = (utilisation - STRAINED_FROM) / (1.0 - STRAINED_FROM);
			return Self {
				angle: 10.0 + 18.0 * into.clamp(0.0, 1.0) as f32,
				swing: 4.0,
			};
		}
		let room = ((STRAINED_FROM - utilisation.max(0.0)) / STRAINED_FROM).clamp(0.0, 1.0);
		Self {
			angle: 7.0 * (1.0 - room as f32),
			swing: 0.0,
		}
	}

	/// The fixed silhouette of the small construction: Holds 0°, Strained 20°, Breaks 42°, and
	/// Can't tell 0° with a ±30° arc.
	#[must_use]
	pub const fn silhouette(verdict: Verdict) -> Self {
		match verdict {
			Verdict::Holds => {
				Self {
					angle: 0.0,
					swing: 0.0,
				}
			}
			Verdict::Strained => {
				Self {
					angle: 20.0,
					swing: 0.0,
				}
			}
			Verdict::Breaks => {
				Self {
					angle: 42.0,
					swing: 0.0,
				}
			}
			Verdict::CantTell => {
				Self {
					angle: 0.0,
					swing: 30.0,
				}
			}
		}
	}
}

/// Every point of one bob, in its construction's grid units.
#[derive(Clone, Debug, PartialEq)]
pub struct BobGeometry {
	/// Which construction this is.
	pub construction: Construction,
	/// The side of the square grid: 100 or 24.
	pub grid: f32,
	/// The lean drawn, in degrees.
	pub angle: f32,
	/// The pivot the line hangs from.
	pub pivot: Point,
	/// The bar at the pivot.
	pub hanger: Segment,
	/// The hanger's stroke width.
	pub hanger_width: f32,
	/// The line from the pivot to the bob.
	pub line: Segment,
	/// The line's stroke width.
	pub line_width: f32,
	/// The small block between the line and the body. The small construction has none.
	pub knob: Option<[Point; 4]>,
	/// The body, a pentagon pointing down.
	pub body: [Point; 5],
	/// Whether the body is an outline only: Can't tell.
	pub hollow: bool,
	/// The outline's stroke width when hollow.
	pub outline_width: f32,
	/// The short line where a true bob would land.
	pub true_mark: Segment,
	/// The true mark's stroke width.
	pub true_mark_width: f32,
	/// The notch at the centre of the large construction's true mark.
	pub notch: Option<Segment>,
	/// The uncertainty arc, when the bob swings.
	pub arc: Option<Arc>,
}

/// The geometry of a bob for `verdict`, drawn `size` logical pixels wide.
///
/// `lean` sets the angle and the swing in the large construction; the small construction always
/// draws the verdict's fixed silhouette.
#[must_use]
pub fn geometry(verdict: Verdict, size: u32, lean: Option<Lean>) -> BobGeometry {
	let construction = Construction::for_size(size);
	let lean = match construction {
		Construction::Large => lean.unwrap_or_else(|| Lean::resting(verdict)),
		Construction::Small => Lean::silhouette(verdict),
	};
	let theta = lean.angle.to_radians();
	let (sin, cos) = theta.sin_cos();
	let hollow = verdict == Verdict::CantTell;

	// The numbers below are the design document's. Local coordinates run across the line (x)
	// and along it from its end (y).
	let (grid, pivot, line_length, body, knob) = match construction {
		Construction::Large => {
			(
				100.0,
				Point::new(50.0, 8.0),
				46.0,
				[
					(-10.0, 4.0),
					(10.0, 4.0),
					(10.0, 10.0),
					(0.0, 34.0),
					(-10.0, 10.0),
				],
				Some([(-3.0, 0.0), (3.0, 0.0), (3.0, 4.0), (-3.0, 4.0)]),
			)
		}
		Construction::Small => {
			(
				24.0,
				// The pivot shifts so a leaning bob stays inside its box.
				Point::new(12.0 - 8.1 * sin, 3.0),
				8.0,
				[
					(-4.5, 0.0),
					(4.5, 0.0),
					(4.5, 2.5),
					(0.0, 10.0),
					(-4.5, 2.5),
				],
				None,
			)
		}
	};
	// A local point (x, y) lands on screen at
	// (Px + (L + y) sin θ + x cos θ, Py + (L + y) cos θ - x sin θ).
	let place = |(x, y): (f32, f32)| {
		Point::new(
			pivot.x + (line_length + y) * sin + x * cos,
			pivot.y + (line_length + y) * cos - x * sin,
		)
	};

	let (hanger_half, hanger_width, line_width) = match construction {
		Construction::Large => (14.0, 4.0, 2.5),
		Construction::Small => (5.0, 2.0, 1.5),
	};
	let (true_mark, true_mark_width, notch) = match construction {
		Construction::Large => {
			(
				Segment {
					from: Point::new(36.0, 95.0),
					to: Point::new(64.0, 95.0),
				},
				2.0,
				Some(Segment {
					from: Point::new(50.0, 91.0),
					to: Point::new(50.0, 98.0),
				}),
			)
		}
		// Centred under the pivot, so a lean visibly misses it.
		Construction::Small => {
			(
				Segment {
					from: Point::new(pivot.x - 6.0, 22.5),
					to: Point::new(pivot.x + 6.0, 22.5),
				},
				1.5,
				None,
			)
		}
	};

	let arc = (lean.swing > 0.0).then(|| {
		let (radius, width, opacity) = match construction {
			Construction::Large => (80.0, 5.0, 0.3),
			Construction::Small => (18.0, 1.5, 1.0),
		};
		let at = |degrees: f32| {
			let (s, c) = degrees.to_radians().sin_cos();
			Point::new(pivot.x + radius * s, pivot.y + radius * c)
		};
		Arc {
			from: at(lean.angle - lean.swing),
			to: at(lean.angle + lean.swing),
			radius,
			width,
			opacity,
		}
	});

	BobGeometry {
		construction,
		grid,
		angle: lean.angle,
		pivot,
		hanger: Segment {
			from: Point::new(pivot.x - hanger_half, pivot.y),
			to: Point::new(pivot.x + hanger_half, pivot.y),
		},
		hanger_width,
		line: Segment {
			from: pivot,
			to: place((0.0, 0.0)),
		},
		line_width,
		knob: knob.map(|points| points.map(place)),
		body: body.map(place),
		hollow,
		outline_width: match construction {
			Construction::Large => 3.0,
			Construction::Small => 1.5,
		},
		true_mark,
		true_mark_width,
		notch,
		arc,
	}
}

/// The size of the drawing's frame, in logical pixels: its width and height.
fn frame(construction: Construction, size: u32) -> (f32, f32) {
	let side = size as f32;
	match construction {
		Construction::Large => (side * LARGE_FRAME_WIDTH / 100.0, side),
		Construction::Small => (side, side),
	}
}

fn move_to(point: Point) -> String {
	format!("M{:.2} {:.2}", point.x, point.y)
}

fn line_to(point: Point) -> String {
	format!("L{:.2} {:.2}", point.x, point.y)
}

fn segment_path(segment: Segment) -> String {
	format!("{}{}", move_to(segment.from), line_to(segment.to))
}

fn polygon_path(points: &[Point]) -> String {
	let mut path = String::new();
	for (index, point) in points.iter().enumerate() {
		path.push_str(&if index == 0 {
			move_to(*point)
		} else {
			line_to(*point)
		});
	}
	path.push('Z');
	path
}

fn arc_path(arc: Arc) -> String {
	// Counter-clockwise on screen, from the smaller angle to the larger, as the design draws it.
	format!(
		"{}A{r} {r} 0 0 0 {:.2} {:.2}",
		move_to(arc.from),
		arc.to.x,
		arc.to.y,
		r = arc.radius
	)
}

fn path(data: &str) -> PathData {
	PathData::parse(data).expect("the bob's path data is built from finite numbers")
}

fn stroke(width: f32) -> Stroke {
	Stroke::new(Paint::CurrentColor, width)
		.expect("a bob stroke width is positive")
		.round()
}

/// One layer: a `Vector` over the whole drawing, painted with one token's colour.
fn layer(
	view_box: ViewBox,
	frame: (f32, f32),
	colour: Token,
	opacity: Option<f32>,
	paths: Vec<VectorPath>,
) -> Element {
	let opacity = opacity.map_or_else(String::new, |opacity| format!("opacity-[{opacity}]"));
	Vector(view_box)
		.paths(paths)
		.class(classes(&[
			&format!(
				"absolute left-0 top-0 w-[{:.2}px] h-[{:.2}px]",
				frame.0, frame.1
			),
			colour.text,
			&opacity,
		]))
		.aria_hidden(true)
}

/// Draws the plumb bob for `verdict`, `size` logical pixels tall.
///
/// `lean` sets the large construction's angle and swing, for a bob that follows a live reading
/// (see [`Lean::from_utilisation`]). Without it the bob rests at its verdict's lean. Above 48 px
/// the drawing is a little wider than `size`, to leave room for the swing arc.
///
/// The bob is decorative. Whatever shows it also names the verdict in words.
#[component]
pub fn PlumbBob(verdict: Verdict, size: u32, lean: Option<Lean>) -> Element {
	let geometry = geometry(verdict, size, lean);
	let frame = frame(geometry.construction, size);
	let view_box = ViewBox::new(
		0.0,
		0.0,
		frame.0 / size as f32 * geometry.grid,
		geometry.grid,
	)
	.expect("a positive size");
	let verdict_colour = verdict::style(verdict).colour;

	let mut layers = Vec::with_capacity(5);
	if let Some(arc) = geometry.arc {
		layers.push(layer(
			view_box,
			frame,
			verdict_colour,
			(arc.opacity < 1.0).then_some(arc.opacity),
			vec![VectorPath::new(path(&arc_path(arc))).stroke(stroke(arc.width))],
		));
	}

	let mut mark = vec![
		VectorPath::new(path(&segment_path(geometry.true_mark)))
			.stroke(stroke(geometry.true_mark_width)),
	];
	if let Some(notch) = geometry.notch {
		let butt = Stroke::new(Paint::CurrentColor, geometry.true_mark_width)
			.expect("a bob stroke width is positive");
		mark.push(VectorPath::new(path(&segment_path(notch))).stroke(butt));
	}
	layers.push(layer(view_box, frame, Tone::Ink3.token(), None, mark));

	layers.push(layer(
		view_box,
		frame,
		Tone::Ink.token(),
		None,
		vec![
			VectorPath::new(path(&segment_path(geometry.hanger)))
				.stroke(stroke(geometry.hanger_width)),
		],
	));

	let mut line = vec![
		VectorPath::new(path(&segment_path(geometry.line))).stroke(stroke(geometry.line_width)),
	];
	if let Some(knob) = geometry.knob {
		line.push(VectorPath::new(path(&polygon_path(&knob))).fill(Paint::CurrentColor));
	}
	layers.push(layer(view_box, frame, Tone::Ink2.token(), None, line));

	let body = VectorPath::new(path(&polygon_path(&geometry.body)));
	let body = if geometry.hollow {
		body.stroke(stroke(geometry.outline_width))
	} else {
		body.fill(Paint::CurrentColor)
	};
	layers.push(layer(view_box, frame, verdict_colour, None, vec![body]));

	View()
		.class(format!("w-[{size}px] h-[{size}px]"))
		.aria_hidden(true)
		.children(layers)
}

#[cfg(test)]
mod tests {
	use super::*;

	/// Close enough for the two-decimal grid the design quotes.
	fn near(a: f32, b: f32) -> bool {
		(a - b).abs() < 0.01
	}

	fn is(point: Point, x: f32, y: f32) -> bool {
		near(point.x, x) && near(point.y, y)
	}

	#[test]
	fn the_large_bob_at_rest_matches_the_design_numbers() {
		let g = geometry(Verdict::Holds, 120, None);
		assert_eq!(g.construction, Construction::Large);
		assert!(near(g.grid, 100.0));
		assert!(is(g.pivot, 50.0, 8.0));
		assert!(is(g.hanger.from, 36.0, 8.0) && is(g.hanger.to, 64.0, 8.0));
		assert!(near(g.hanger_width, 4.0));
		// The line is 46 long and hangs straight down.
		assert!(is(g.line.to, 50.0, 54.0));
		assert!(near(g.line_width, 2.5));
		let knob = g.knob.expect("the large bob has a knob");
		assert!(is(knob[0], 47.0, 54.0) && is(knob[1], 53.0, 54.0));
		assert!(is(knob[2], 53.0, 58.0) && is(knob[3], 47.0, 58.0));
		assert!(is(g.body[0], 40.0, 58.0) && is(g.body[1], 60.0, 58.0));
		assert!(is(g.body[2], 60.0, 64.0) && is(g.body[3], 50.0, 88.0));
		assert!(is(g.body[4], 40.0, 64.0));
		assert!(is(g.true_mark.from, 36.0, 95.0) && is(g.true_mark.to, 64.0, 95.0));
		assert!(near(g.true_mark_width, 2.0));
		let notch = g.notch.expect("the large mark has a notch");
		assert!(is(notch.from, 50.0, 91.0) && is(notch.to, 50.0, 98.0));
		assert!(g.arc.is_none() && !g.hollow);
	}

	#[test]
	fn a_lean_moves_every_point_by_the_placement_formula() {
		let g = geometry(
			Verdict::Strained,
			120,
			Some(Lean {
				angle: 38.0,
				swing: 0.0,
			}),
		);
		let (sin, cos) = 38.0_f32.to_radians().sin_cos();
		// The line's end is L = 46 from the pivot, along the lean.
		assert!(is(g.line.to, 50.0 + 46.0 * sin, 8.0 + 46.0 * cos));
		// The body's tip is (0, 34) in local coordinates: 80 from the pivot at any angle.
		assert!(is(g.body[3], 50.0 + 80.0 * sin, 8.0 + 80.0 * cos));
		// The body's top-left corner (-10, 4).
		assert!(is(
			g.body[0],
			50.0 + 50.0 * sin - 10.0 * cos,
			8.0 + 50.0 * cos + 10.0 * sin
		));
		// The true mark stays where a true bob would land: the miss is the reading.
		assert!(is(g.true_mark.from, 36.0, 95.0));
	}

	#[test]
	fn a_lean_keeps_every_points_distance_from_the_pivot() {
		// The geometry is computed, not rotated, but it must agree with a rotation about the pivot.
		let rest = geometry(Verdict::Holds, 120, None);
		let leaning = geometry(
			Verdict::Holds,
			120,
			Some(Lean {
				angle: 25.0,
				swing: 0.0,
			}),
		);
		let distance = |g: &BobGeometry, p: Point| (p.x - g.pivot.x).hypot(p.y - g.pivot.y);
		for (a, b) in rest.body.iter().zip(&leaning.body) {
			assert!(near(distance(&rest, *a), distance(&leaning, *b)));
		}
	}

	#[test]
	fn the_swing_arc_spans_the_lean_plus_or_minus_the_swing_on_a_radius_of_80() {
		let g = geometry(Verdict::Breaks, 120, None);
		assert!(near(g.angle, 38.0));
		let arc = g.arc.expect("breaks swings");
		assert!(near(arc.radius, 80.0) && near(arc.width, 5.0) && near(arc.opacity, 0.3));
		let at = |degrees: f32| {
			let (s, c) = degrees.to_radians().sin_cos();
			(50.0 + 80.0 * s, 8.0 + 80.0 * c)
		};
		let (x0, y0) = at(26.0);
		let (x1, y1) = at(50.0);
		assert!(is(arc.from, x0, y0));
		assert!(is(arc.to, x1, y1));

		let cant_tell = geometry(Verdict::CantTell, 120, None);
		assert!(cant_tell.hollow);
		let arc = cant_tell.arc.expect("can't tell swings slowly");
		let (x0, _) = at(-22.0);
		assert!(near(arc.from.x, x0));
	}

	#[test]
	fn the_small_bob_snaps_to_four_silhouettes() {
		for (verdict, angle, swing) in [
			(Verdict::Holds, 0.0, 0.0),
			(Verdict::Strained, 20.0, 0.0),
			(Verdict::Breaks, 42.0, 0.0),
			(Verdict::CantTell, 0.0, 30.0),
		] {
			// A lean is ignored at this size.
			let g = geometry(
				verdict,
				24,
				Some(Lean {
					angle: 5.0,
					swing: 9.0,
				}),
			);
			assert_eq!(g.construction, Construction::Small);
			assert!(near(g.angle, angle), "{verdict:?}");
			assert_eq!(g.arc.is_some(), swing > 0.0, "{verdict:?}");
			if let Some(arc) = g.arc {
				assert!(near(arc.radius, 18.0) && near(arc.width, 1.5) && near(arc.opacity, 1.0));
			}
		}
	}

	#[test]
	fn the_small_construction_matches_the_design_numbers() {
		let g = geometry(Verdict::Strained, 24, None);
		let (sin, cos) = 20.0_f32.to_radians().sin_cos();
		// The pivot slides left so a leaning bob stays in its box.
		assert!(is(g.pivot, 12.0 - 8.1 * sin, 3.0));
		assert!(near(g.hanger.from.x, g.pivot.x - 5.0) && near(g.hanger.to.x, g.pivot.x + 5.0));
		assert!(near(g.hanger.from.y, 3.0) && near(g.hanger_width, 2.0));
		assert!(near(g.line_width, 1.5));
		assert!(is(g.line.to, g.pivot.x + 8.0 * sin, 3.0 + 8.0 * cos));
		assert!(g.knob.is_none() && g.notch.is_none());
		// The tip of the body is 18 from the pivot.
		assert!(is(g.body[3], g.pivot.x + 18.0 * sin, 3.0 + 18.0 * cos));
		// The true mark is 12 wide, centred under the pivot, at y 22.5.
		assert!(
			near(g.true_mark.from.x, g.pivot.x - 6.0) && near(g.true_mark.to.x, g.pivot.x + 6.0)
		);
		assert!(near(g.true_mark.from.y, 22.5) && near(g.true_mark_width, 1.5));
	}

	#[test]
	fn a_leaning_small_bob_stays_inside_its_box() {
		for verdict in [
			Verdict::Holds,
			Verdict::Strained,
			Verdict::Breaks,
			Verdict::CantTell,
		] {
			let g = geometry(verdict, 24, None);
			let mut points = vec![
				g.hanger.from,
				g.hanger.to,
				g.line.to,
				g.true_mark.from,
				g.true_mark.to,
			];
			points.extend(g.body);
			points.extend(g.arc.map(|arc| [arc.from, arc.to]).into_iter().flatten());
			for point in points {
				assert!(
					(0.0..=24.0).contains(&point.x) && (0.0..=24.0).contains(&point.y),
					"{verdict:?} leaves the box at ({}, {})",
					point.x,
					point.y
				);
			}
		}
	}

	#[test]
	fn forty_eight_pixels_is_small_and_forty_nine_is_large() {
		assert_eq!(Construction::for_size(48), Construction::Small);
		assert_eq!(Construction::for_size(49), Construction::Large);
	}

	#[test]
	fn lean_follows_the_utilisation_bands() {
		let holds_far = Lean::from_utilisation(0.0);
		assert!(near(holds_far.angle, 0.0) && near(holds_far.swing, 0.0));
		let holds_edge = Lean::from_utilisation(STRAINED_FROM);
		assert!(near(holds_edge.angle, 7.0));
		let strained_low = Lean::from_utilisation(0.9001);
		assert!((10.0..10.1).contains(&strained_low.angle));
		let strained_high = Lean::from_utilisation(1.0);
		assert!(near(strained_high.angle, 28.0) && near(strained_high.swing, 4.0));
		let breaks = Lean::from_utilisation(1.0001);
		assert!(near(breaks.angle, 38.0) && near(breaks.swing, 12.0));
		let cant_tell = Lean::from_utilisation(f64::NAN);
		assert!(near(cant_tell.angle, 0.0) && near(cant_tell.swing, 22.0));
	}

	#[test]
	fn the_lean_never_decreases_as_the_claim_gets_harder() {
		let mut last = -1.0;
		for step in 0..=140 {
			let lean = Lean::from_utilisation(f64::from(step) / 100.0);
			assert!(
				lean.angle >= last,
				"utilisation {}",
				f64::from(step) / 100.0
			);
			last = lean.angle;
		}
	}

	#[test]
	fn the_drawing_builds_for_every_verdict_and_size() {
		for verdict in [
			Verdict::Holds,
			Verdict::Strained,
			Verdict::Breaks,
			Verdict::CantTell,
		] {
			for size in [16, 24, 28, 32, 40, 48, 64, 96, 200] {
				let bob = PlumbBob(verdict, size, None);
				assert!(bob.children.len() >= 4, "{verdict:?} at {size}");
			}
		}
	}
}
