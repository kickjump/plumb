//! The kit's icons, drawn as vector paths, so native draws them with the `Vector` primitive.

use leptoskit::prelude::*;

use super::theme::Tone;
use super::theme::classes;

/// An icon. Each is a stroke on a 24 × 24 grid, painted with the text colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glyph {
	/// A chevron pointing left: back one level.
	Back,
	/// A cross: close or cancel.
	Close,
	/// An arrow pointing right: go, submit.
	Go,
	/// A plus.
	Plus,
	/// A minus.
	Minus,
	/// A chevron pointing right: opens something.
	Chevron,
	/// A tick.
	Check,
	/// A box with an arrow leaving it: share.
	Share,
	/// A clock face for the moment on the globe.
	Clock,
}

impl Glyph {
	/// The SVG path data on the 24 × 24 grid.
	#[must_use]
	pub const fn path(self) -> &'static str {
		match self {
			Self::Back => "M15 5l-7 7 7 7",
			Self::Close => "M6 6l12 12M18 6L6 18",
			Self::Go => "M5 12h13M13 6l6 6-6 6",
			Self::Plus => "M12 5v14M5 12h14",
			Self::Minus => "M5 12h14",
			Self::Chevron => "M9 6l6 6-6 6",
			Self::Check => "M5 12l4 4 10-10",
			Self::Share => "M12 3v12M7 8l5-5 5 5M5 14v6h14v-6",
			Self::Clock => "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18m0 4v5l3 2",
		}
	}

	/// The stroke width on the 24 × 24 grid.
	#[must_use]
	pub const fn stroke(self) -> f32 {
		match self {
			Self::Check => 2.5,
			_ => 2.0,
		}
	}
}

/// Draws `glyph` in `size` logical pixels, in the ink of `tone`. Decorative: the control that
/// holds an icon carries the accessible name.
#[component]
pub fn Icon(glyph: Glyph, size: u32, tone: Tone) -> Element {
	let view_box = ViewBox::new(0.0, 0.0, 24.0, 24.0).expect("a positive size");
	let data = PathData::parse(glyph.path()).expect("the glyph's path data is valid");
	let stroke = Stroke::new(Paint::CurrentColor, glyph.stroke())
		.expect("a positive width")
		.round();
	Vector(view_box)
		.path(VectorPath::new(data).stroke(stroke))
		.class(classes(&[
			&format!("w-[{size}px] h-[{size}px]"),
			tone.class(),
		]))
		.aria_hidden(true)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn every_glyph_parses_and_draws() {
		for glyph in [
			Glyph::Back,
			Glyph::Close,
			Glyph::Go,
			Glyph::Plus,
			Glyph::Minus,
			Glyph::Chevron,
			Glyph::Check,
			Glyph::Share,
		] {
			assert!(PathData::parse(glyph.path()).is_ok(), "{glyph:?}");
			drop(Icon(glyph, 20, Tone::Ink2));
		}
	}
}
