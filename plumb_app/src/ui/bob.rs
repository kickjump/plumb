//! The same peg, string and weight at every scale.

use leptoskit::prelude::*;
use leptoskit_skribble::ink::layer;
use leptoskit_skribble::skribble_core::InkDrawing;
use leptoskit_skribble::skribble_core::InkScaling;
use plumb_engine::Verdict;

use super::ink::CONTROL;
use super::ink::NOTE;
use super::ink::THEME;
use super::ink::tone;
use super::verdict;

const LIMIT: f64 = 30.0;
const MAX_LEAN: f64 = 52.0;
type Point = [f64; 2];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lean {
	pub(super) angle: f64,
}

impl Lean {
	pub const fn resting(verdict: Verdict) -> Self {
		Self {
			angle: match verdict {
				Verdict::Holds | Verdict::CantTell => 0.0,
				Verdict::Strained => 28.5,
				Verdict::Breaks => 39.0,
			},
		}
	}

	#[must_use]
	pub fn from_utilisation(utilisation: f64) -> Self {
		Self {
			angle: if utilisation.is_nan() {
				0.0
			} else {
				(utilisation * LIMIT).clamp(0.0, MAX_LEAN)
			},
		}
	}

	pub fn caption(self, verdict: Verdict) -> &'static str {
		if verdict == Verdict::CantTell {
			"The test cannot place the bob on the scale."
		} else if self.angle > LIMIT {
			"The lean shows how far past the limit this goes."
		} else {
			"The lean shows how much of the limit this uses."
		}
	}
}

fn place(pivot: Point, angle: f64, across: f64, along: f64) -> Point {
	let (sin, cos) = angle.to_radians().sin_cos();
	[
		pivot[0] + along * sin + across * cos,
		pivot[1] + along * cos - across * sin,
	]
}

fn line(a: Point, b: Point) -> String {
	format!("M{:.2} {:.2}L{:.2} {:.2}", a[0], a[1], b[0], b[1])
}

fn dashed(a: Point, b: Point, on: f64, off: f64) -> String {
	let length = (b[0] - a[0]).hypot(b[1] - a[1]);
	let at = |d: f64| {
		[
			a[0] + (b[0] - a[0]) * d / length,
			a[1] + (b[1] - a[1]) * d / length,
		]
	};
	let mut path = String::new();
	let mut d = 0.0;
	while d < length {
		path.push_str(&line(at(d), at((d + on).min(length))));
		d += on + off;
	}
	path
}

fn polygon(points: &[Point]) -> String {
	use std::fmt::Write as _;
	let mut path = String::new();
	for (index, [x, y]) in points.iter().enumerate() {
		let command = if index == 0 { 'M' } else { 'L' };
		let _ = write!(path, "{command}{x:.2} {y:.2}");
	}
	path.push('Z');
	path
}

#[component]
pub fn PlumbBob(verdict: Verdict, size: u32, lean: Option<Lean>) -> Element {
	bob(verdict, size, lean, false)
}

pub(super) fn bob(verdict: Verdict, size: u32, lean: Option<Lean>, pushed: bool) -> Element {
	let angle = lean.unwrap_or_else(|| Lean::resting(verdict)).angle;
	super::ink::cached(format!("bob/{verdict:?}/{size}/{angle}/{pushed}"), || {
		draw_bob(verdict, size, lean, pushed)
	})
}

fn draw_bob(verdict: Verdict, size: u32, lean: Option<Lean>, pushed: bool) -> Element {
	let large = size > 48;
	let height = f64::from(size);
	let scale = height / 112.0;
	let pivot = if large { [26.0, 5.0] } else { [46.0, 7.0] };
	let width = if large { height * 1.12 } else { height * 1.18 };
	let unknown = verdict == Verdict::CantTell;
	let angle = if unknown {
		0.0
	} else {
		lean.unwrap_or_else(|| Lean::resting(verdict)).angle
	};
	let at = |x, y| place(pivot, angle, x, y);
	let mut drawing = InkDrawing::new(width / scale, 112.0, InkScaling::Fit);
	let ink = THEME.ink();
	let muted = THEME.muted_ink();
	let accent = tone(verdict::style(verdict).wash);
	let pen = if large { NOTE } else { 3.2 };

	if large && !unknown {
		let low = place(pivot, 0.0, 0.0, 96.0);
		let end = place(pivot, MAX_LEAN, 0.0, 96.0);
		let limit = [
			place(pivot, LIMIT, 0.0, 92.0),
			place(pivot, LIMIT, 0.0, 102.0),
		];
		drawing.push_stroke(dashed(pivot, low, 3.0, 3.5), muted, NOTE);
		drawing.push_stroke(
			format!(
				"M{:.2} {:.2}A96 96 0 0 0 {:.2} {:.2}",
				low[0], low[1], end[0], end[1]
			),
			muted,
			0.8,
		);
		drawing.push_stroke(line(limit[0], limit[1]), ink, CONTROL);
	}

	drawing.push_fill(
		polygon(&[
			[pivot[0] - 18.0, pivot[1] - 0.6],
			[pivot[0] + 2.0, pivot[1] - 1.8],
			[pivot[0] + 20.0, pivot[1] - 0.3],
			[pivot[0] + 18.0, pivot[1] + 0.9],
			[pivot[0] - 2.0, pivot[1] + 1.6],
			[pivot[0] - 18.0, pivot[1] + 0.5],
		]),
		ink,
	);
	let tether = if unknown {
		dashed(pivot, at(0.0, 54.0), 4.0, 4.0)
	} else {
		line(pivot, at(0.0, 54.0))
	};
	drawing.push_stroke(tether, ink, pen);
	let cone = [
		at(-12.0, 60.0),
		at(12.0, 60.0),
		at(13.5, 67.0),
		at(0.0, 96.0),
		at(-13.5, 67.0),
	];
	if unknown {
		let outline = (0..cone.len())
			.map(|i| dashed(cone[i], cone[(i + 1) % cone.len()], 5.0, 4.0))
			.collect();
		drawing.push_stroke(outline, ink, pen);
	} else {
		drawing.push_fill(polygon(&cone), if pushed { THEME.paper() } else { accent });
		if pushed {
			let strokes = (0..7)
				.map(|i| {
					let y = f64::from(i) * 4.0;
					line(at(-10.0 + y * 0.30, 63.0 + y), at(9.0 - y * 0.31, 67.0 + y))
				})
				.collect();
			drawing.push_stroke(strokes, accent, NOTE);
		}
		drawing.push_stroke(polygon(&cone), ink, pen);
		drawing.push_fill(
			polygon(&[at(-4.0, 54.0), at(4.0, 54.0), at(4.0, 60.0), at(-4.0, 60.0)]),
			ink,
		);
	}

	View()
		.class(format!("relative shrink-0 w-[{width:.2}px] h-[{size}px]"))
		.aria_hidden(true)
		.child(layer(&drawing))
		.children((large && !unknown).then(|| {
			Text("limit").class(format!(
				"absolute top-[{:.1}px] left-[{:.1}px] text-[10px] {}",
				scale * 93.0,
				scale * 80.0,
				super::theme::color::INK_2.text
			))
		}))
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn resting_bob_uses_the_same_geometry_at_every_size() {
		assert_eq!(place([26.0, 5.0], 0.0, 0.0, 96.0), [26.0, 101.0]);
		for size in [16, 28, 48, 64, 96, 120] {
			assert!(!PlumbBob(Verdict::Holds, size, None).children.is_empty());
		}
	}

	#[test]
	fn leaning_keeps_the_string_and_weight_on_the_same_axis() {
		let pivot = [26.0, 5.0];
		for angle in [0.0, 18.0, 30.0, 52.0] {
			let end = place(pivot, angle, 0.0, 54.0);
			let tip = place(pivot, angle, 0.0, 96.0);
			let cross = (end[0] - pivot[0]) * (tip[1] - pivot[1])
				- (end[1] - pivot[1]) * (tip[0] - pivot[0]);
			assert!(cross.abs() < 1e-9);
			assert!(((tip[0] - pivot[0]).hypot(tip[1] - pivot[1]) - 96.0).abs() < 1e-9);
		}
	}

	#[test]
	fn unknown_is_plumb_and_uses_separate_dash_segments() {
		assert_eq!(Lean::resting(Verdict::CantTell).angle, 0.0);
		assert!(
			dashed([0.0, 0.0], [0.0, 25.0], 3.0, 3.5)
				.matches('M')
				.count()
				> 1
		);
	}

	#[test]
	fn the_limit_is_at_one_and_a_break_leans_proportionally_until_capped() {
		assert_eq!(Lean::from_utilisation(0.0).angle, 0.0);
		assert_eq!(Lean::from_utilisation(1.0).angle, LIMIT);
		assert!(Lean::from_utilisation(1.1).angle > LIMIT);
		assert!(Lean::from_utilisation(1.2).angle > Lean::from_utilisation(1.1).angle);
		assert_eq!(Lean::from_utilisation(10.0).angle, MAX_LEAN);
		for verdict in verdict::ALL {
			for size in [16, 24, 28, 32, 40, 48, 64, 96, 200] {
				assert!(!PlumbBob(verdict, size, None).children.is_empty());
			}
		}
	}

	#[test]
	fn the_angle_never_decreases_when_more_of_the_limit_is_used() {
		let mut last = 0.0;
		for utilization in (0..220).map(|step| f64::from(step) / 100.0) {
			let angle = Lean::from_utilisation(utilization).angle;
			assert!(angle >= last);
			last = angle;
		}
	}

	#[test]
	fn the_weight_stays_inside_the_small_and_large_canvases() {
		for (pivot, width) in [([26.0, 5.0], 112.0), ([46.0, 7.0], 132.16)] {
			for angle in [0.0, LIMIT, MAX_LEAN] {
				for (x, y) in [
					(-12.0, 60.0),
					(12.0, 60.0),
					(13.5, 67.0),
					(0.0, 96.0),
					(-13.5, 67.0),
				] {
					let [x, y] = place(pivot, angle, x, y);
					assert!((0.0..=width).contains(&x) && (0.0..=112.0).contains(&y));
				}
			}
		}
	}

	#[test]
	fn the_lean_caption_explains_the_measure_and_its_limits() {
		assert!(
			Lean::from_utilisation(0.75)
				.caption(Verdict::Holds)
				.contains("uses")
		);
		assert!(
			Lean::from_utilisation(1.15)
				.caption(Verdict::Breaks)
				.contains("past the limit")
		);
		assert!(
			Lean::from_utilisation(f64::NAN)
				.caption(Verdict::CantTell)
				.contains("cannot")
		);
	}
}
