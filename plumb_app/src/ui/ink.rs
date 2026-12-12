//! Shared surfaces and geometry for Plumb’s instrument drawings.

use std::cell::RefCell;
use std::collections::HashMap;

use leptoskit::prelude::*;
use leptoskit_skribble::Palette;
use leptoskit_skribble::Theme;
use leptoskit_skribble::Tone;
use leptoskit_skribble::colorway::Rgba;
use leptoskit_skribble::ink::layer;
use leptoskit_skribble::ink::tone_class;
use leptoskit_skribble::skribble_core::InkDrawing;
use leptoskit_skribble::skribble_core::InkScaling;

use super::theme::Token;
use super::theme::classes;
use super::theme::color;

pub const NOTE: f32 = 1.0;
pub const CONTROL: f32 = 1.5;
pub const SHEET: f32 = 2.0;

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
	ink: rgb(0x142133),
	paper: rgb(0xffffff),
	muted_ink: rgb(0x465a70),
	marker: rgb(0xe7eef6),
	accent: rgb(0xffb650),
	active: rgb(0xf7a12f),
	washes: &[rgb(0xffffff)],
};

const DARK: Palette = Palette {
	ink: rgb(0xedf3fa),
	paper: rgb(0x121b27),
	muted_ink: rgb(0xa3b3c6),
	marker: rgb(0x1b2736),
	accent: rgb(0xffb650),
	active: rgb(0xf7a12f),
	washes: &[rgb(0x121b27)],
};

pub const THEME: Theme = Theme {
	light: LIGHT,
	dark: DARK,
	stroke_width: CONTROL,
	roughness: 0.0,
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

/// Native borders keep their width and radius even when the container changes size.
fn surface(radius: &str, edge: Tone, fill: Option<Tone>) -> Element {
	let view = View()
		.class(classes(&[
			"absolute inset-0 border",
			radius,
			&tone_class("border", edge),
		]))
		.aria_hidden(true)
		.test_id("plumb-ink-layer");
	match fill {
		Some(fill) => view.class(tone_class("bg", fill)),
		None => view,
	}
}

pub fn frame(width: f64, height: f64, pen: f32, _seed: i64, fill: Option<Tone>) -> Element {
	let (radius, edge) = if pen == SHEET {
		("rounded-3xl", color::RIM)
	} else if pen == CONTROL {
		("rounded-xl", color::EDGE)
	} else {
		("rounded-2xl", color::LINE)
	};
	let radius = if width.min(height) <= 32.0 {
		"rounded-lg"
	} else {
		radius
	};
	surface(radius, tone(edge), fill)
}

pub fn ellipse(width: f64, height: f64, pen: Tone, fill: Option<Tone>, _seed: i64) -> Element {
	surface(
		&format!("rounded-[{}px]", width.min(height) / 2.0),
		pen,
		fill,
	)
}

pub fn dashed_slip() -> Element {
	surface(
		"rounded-2xl",
		tone(color::EDGE),
		Some(tone(color::SURFACE_2)),
	)
}

pub fn rod(_seed: i64, _width: f64) -> Element {
	View()
		.class("h-[6px] justify-center")
		.aria_hidden(true)
		.child(View().class(classes(&["h-[1px]", color::LINE.bg])))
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

pub(super) fn dashed_square() -> Element {
	cached("dashed-square".into(), || {
		let mut drawing = InkDrawing::new(28.0, 28.0, InkScaling::Stretch);
		drawing.push_stroke(
			"M3 3h7 M17 3h8 M3 25h7 M17 25h8 M3 3v7 M3 17v8 M25 3v7 M25 17v8".into(),
			THEME.ink(),
			CONTROL,
		);
		layer(&drawing).test_id("plumb-ink-layer")
	})
}
