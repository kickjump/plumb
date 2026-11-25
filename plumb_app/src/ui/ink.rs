//! Plumb's palette and its shared Skribble surfaces.

use std::cell::RefCell;
use std::collections::HashMap;

use leptoskit::prelude::*;
use leptoskit_skribble::Palette;
use leptoskit_skribble::Theme;
use leptoskit_skribble::Tone;
use leptoskit_skribble::colorway::Rgba;
use leptoskit_skribble::ink::layer;
use leptoskit_skribble::skribble_core::Canvas;
use leptoskit_skribble::skribble_core::Ink;
use leptoskit_skribble::skribble_core::InkDrawing;
use leptoskit_skribble::skribble_core::InkScaling;
use leptoskit_skribble::skribble_core::InkShape;

use super::theme::Token;

pub const NOTE: f32 = 1.2;
pub const CONTROL: f32 = 1.8;
pub const SHEET: f32 = 2.6;

thread_local! {
	static DRAWINGS: RefCell<HashMap<String, Element>> = RefCell::new(HashMap::new());
}

/// Keep the immutable SDK drawing shared when its seed, geometry and paint are unchanged.
pub(super) fn cached(key: String, draw: impl FnOnce() -> Element) -> Element {
	if let Some(drawing) = DRAWINGS.with(|cache| cache.borrow().get(&key).cloned()) {
		return drawing;
	}

	let drawing = draw();
	DRAWINGS.with(|cache| {
		let mut cache = cache.borrow_mut();
		if cache.len() >= 256 {
			cache.clear();
		}
		cache.insert(key, drawing.clone());
	});
	drawing
}

const fn rgb(hex: u32) -> Rgba {
	Rgba {
		red: (hex >> 16) as u8,
		green: (hex >> 8) as u8,
		blue: hex as u8,
		alpha: 255,
	}
}

const LIGHT: Palette = Palette {
	ink: rgb(0x34283f),
	paper: rgb(0xfffaf0),
	muted_ink: rgb(0x5d5063),
	marker: rgb(0xeadcc0),
	accent: rgb(0x34283f),
	washes: &[rgb(0xfffaf0)],
};

const DARK: Palette = Palette {
	ink: rgb(0xf1e8d8),
	paper: rgb(0x2b2630),
	muted_ink: rgb(0xbcb0bf),
	marker: rgb(0x4a4053),
	accent: rgb(0xf1e8d8),
	washes: &[rgb(0x2b2630)],
};

pub const THEME: Theme = Theme {
	light: LIGHT,
	dark: DARK,
	stroke_width: CONTROL,
	roughness: 0.9,
};

pub fn tone(token: Token) -> Tone {
	fn colour(hex: &str) -> Rgba {
		rgb(u32::from_str_radix(&hex[1..], 16).expect("a theme colour is RGB hex"))
	}
	Tone {
		light: colour(token.paper),
		dark: colour(token.night),
	}
}

pub fn seed(label: &str) -> i64 {
	i64::from(
		label.bytes().fold(17_u32, |hash, byte| {
			hash.wrapping_mul(31).wrapping_add(u32::from(byte))
		}) & 0x7fff_ffff,
	)
}

pub fn frame(width: f64, height: f64, pen: f32, seed: i64, fill: Option<Tone>) -> Element {
	cached(
		format!("frame/{width}/{height}/{pen}/{seed}/{fill:?}"),
		|| {
			let outline = Ink::outline(
				InkShape::Rectangle,
				Canvas::new(width, height).inset(3.0),
				seed,
				Theme {
					stroke_width: pen,
					..THEME
				},
			);
			let outline = match fill {
				Some(fill) => outline.filled(leptoskit_skribble::FillStyle::Solid, fill),
				None => outline,
			};
			let mut drawing = outline.drawing();
			if pen == SHEET {
				let x = width - 1.0;
				let y = height - 1.0;
				let pale = |mut colour: Rgba| {
					colour.alpha = 128;
					colour
				};
				let tone = THEME.ink();
				drawing.push_stroke(
					format!(
						"M{} {y}Q{} {} {x} {y}Q{} {} {x} {}",
						width * 0.19,
						width * 0.67,
						y - 1.2,
						x - 0.9,
						y * 0.62,
						y * 0.17
					),
					Tone {
						light: pale(tone.light),
						dark: pale(tone.dark),
					},
					NOTE,
				);
			}
			layer(&drawing).test_id("plumb-ink-layer")
		},
	)
}

pub fn ellipse(width: f64, height: f64, pen: Tone, fill: Option<Tone>, seed: i64) -> Element {
	cached(
		format!("ellipse/{width}/{height}/{pen:?}/{fill:?}/{seed}"),
		|| {
			let shape = Ink::outline(
				InkShape::Ellipse,
				Canvas::new(width, height).inset(3.0),
				seed,
				THEME,
			)
			.outlined(pen);
			let shape = match fill {
				Some(fill) => shape.filled(leptoskit_skribble::FillStyle::Solid, fill),
				None => shape,
			};
			layer(&shape.drawing()).test_id("plumb-ink-layer")
		},
	)
}

pub fn dashed_slip() -> Element {
	cached("dashed-slip".into(), || {
		let mut drawing = InkDrawing::new(420.0, 150.0, InkScaling::Stretch);
		let mut path = String::new();
		for x in (4..414).step_by(11) {
			path.push_str(&format!("M{x} 2l7 0 M{x} 148l7 0"));
		}
		for y in (4..144).step_by(11) {
			path.push_str(&format!("M2 {y}l0 7 M418 {y}l0 7"));
		}
		drawing.push_stroke(path, THEME.ink(), NOTE);
		layer(&drawing).test_id("plumb-ink-layer")
	})
}

pub fn rod(seed: i64, width: f64) -> Element {
	let shape = Ink::outline(
		InkShape::Rule,
		Canvas::new(width, 6.0).inset(2.0),
		seed,
		Theme {
			stroke_width: SHEET,
			..THEME
		},
	);
	View()
		.class("relative h-[6px]")
		.child(layer(&shape.drawing()))
}

pub fn pin_stem([offset_x, offset_y]: [f64; 2]) -> Element {
	let width = 32.0 + offset_x.abs();
	let left = -offset_x.max(0.0);
	let peg = 16.0 - left;
	let x = peg - offset_x;
	let y = 14.0 - offset_y;
	let height = y + 5.0;
	let mut drawing = InkDrawing::new(width, height, InkScaling::Fit);
	let mark = format!(
		"M{peg} 0Q{peg} 7 {x} {y} M{} {y}h8 M{x} {}v8",
		x - 4.0,
		y - 4.0
	);
	drawing.push_stroke(mark.clone(), tone(super::theme::color::SLATE), 4.2);
	drawing.push_stroke(mark, tone(super::theme::color::ON_GLOBE), NOTE);
	View().class("relative h-4 w-8").aria_hidden(true).child(
		View()
			.class(format!(
				"absolute top-0 left-[{left}px] w-[{width}px] h-[{height}px]"
			))
			.child(layer(&drawing)),
	)
}

pub fn unverified_disc() -> Element {
	cached("unverified-disc".into(), || {
		let mut drawing = InkDrawing::new(32.0, 32.0, InkScaling::Fit);
		drawing.push_fill(
			"M16 2A14 14 0 0 1 16 30A14 14 0 0 1 16 2Z".into(),
			THEME.paper(),
		);
		let path = (0..8)
			.map(|index| {
				let at = |step: f64| {
					let angle = (f64::from(index) + step) * std::f64::consts::FRAC_PI_4;
					let (sin, cos) = angle.sin_cos();
					format!("{:.2} {:.2}", 16.0 + 14.0 * cos, 16.0 + 14.0 * sin)
				};
				format!("M{}A14 14 0 0 1 {}", at(0.0), at(0.64))
			})
			.collect();
		drawing.push_stroke(path, THEME.ink(), NOTE);
		layer(&drawing)
	})
}
