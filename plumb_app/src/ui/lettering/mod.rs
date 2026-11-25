//! Accessible lettering from SkribbleNotoSketch outlines. Paragraphs and controls use system type.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt::Write as _;

use leptoskit::prelude::*;
use leptoskit_skribble::ink::layer;
use leptoskit_skribble::skribble_core::InkDrawing;
use leptoskit_skribble::skribble_core::InkScaling;

use super::ink;
use super::theme::Token;

#[rustfmt::skip]
mod glyphs;

type LetterKey = (String, u32, &'static str, bool);
thread_local! {
	static LETTERS: RefCell<HashMap<LetterKey, Element>> = RefCell::new(HashMap::new());
}

pub(super) fn lettering(text: String, size: u32, colour: Token) -> Element {
	cached_lettering(text, size, colour, false)
}

pub(super) fn haloed(text: String, size: u32, colour: Token) -> Element {
	cached_lettering(text, size, colour, true)
}

fn cached_lettering(text: String, size: u32, colour: Token, halo: bool) -> Element {
	LETTERS.with(|cache| {
		let key = (text, size, colour.text, halo);
		let mut cache = cache.borrow_mut();
		if let Some(ink) = cache.get(&key) {
			return ink.clone();
		}
		if cache.len() >= 128 {
			cache.clear();
		}
		let ink = letter(key.0.clone(), size, colour, halo);
		cache.insert(key, ink.clone());
		ink
	})
}

pub(super) fn heading(text: String, size: u32, level: u32) -> Element {
	let mut lines: Vec<String> = Vec::new();
	let mut line = String::new();
	let mut width = 0;
	let measure = |word: &str| -> u32 {
		word.chars()
			.map(|c| glyphs::outlines(c).map_or(620, |outlines| u32::from(outlines[0].0)))
			.sum()
	};
	for word in text.split_whitespace() {
		let next = measure(word) + 290;
		if !line.is_empty() && (width + next) * size > 304_000 {
			lines.push(std::mem::take(&mut line));
			width = 0;
		}
		if !line.is_empty() {
			line.push(' ');
		}
		line.push_str(word);
		width += next;
	}
	lines.push(line);
	View()
		.role(leptoskit::native::Role::Heading)
		.aria_level(level)
		.aria_label(text)
		.children(
			lines
				.into_iter()
				.map(|line| lettering(line, size, super::theme::color::INK).aria_hidden(true)),
		)
}

fn letter(text: String, size: u32, colour: Token, halo: bool) -> Element {
	let Some((paths, width, height)) = outlines(&text, size) else {
		return Text(text).class(format!(
			"text-[{}px] font-semibold {}",
			size * 84 / 100,
			colour.text
		));
	};

	View()
		.class(format!(
			"relative h-[{height:.1}px] w-[{width:.1}px] max-w-full"
		))
		.role(leptoskit::native::Role::Img)
		.aria_label(text)
		.children(
			paths
				.into_iter()
				.filter(|path| !path.is_empty())
				.map(|path| {
					let tone = ink::tone(colour);
					let mut drawing = InkDrawing::new(width, height, InkScaling::Fit);
					if halo {
						drawing.push_stroke(path.clone(), ink::THEME.paper(), 2.1);
					}
					drawing.push_fill(path.clone(), tone);
					drawing.push_stroke(path, tone, size as f32 * 0.05);
					layer(&drawing)
				}),
		)
}

fn outlines(text: &str, size: u32) -> Option<(Vec<String>, f64, f64)> {
	let scale = f64::from(size) / 1000.0;
	let mut paths = Vec::new();
	let mut data = String::new();
	let mut advance = 32.0;
	let seed = ink::seed(text) as usize;
	for (index, c) in text.chars().enumerate() {
		let outlines = glyphs::outlines(c)?;
		let (width, path) = outlines[(seed + index) % outlines.len()];
		// The native bridge caps each node's serialized properties at 64 KiB.
		// Split at glyph boundaries, leaving headroom for encoding both paints.
		if cfg!(feature = "native") && data.len() > 4096 {
			paths.push(std::mem::take(&mut data));
		}
		let mut words = path.split_whitespace();
		while let Some(command) = words.next() {
			let pairs = match command {
				"M" | "L" => 1,
				"Q" => 2,
				"C" => 3,
				"Z" => 0,
				_ => return None,
			};
			data.push_str(command);
			for _ in 0..pairs {
				let x = words.next()?.parse::<f64>().ok()?;
				let y = words.next()?.parse::<f64>().ok()?;
				let _ = write!(
					data,
					"{:.2} {:.2} ",
					(advance + 0.92 * x - 0.065 * y) * scale,
					(930.0 + y) * scale
				);
			}
		}
		advance += f64::from(width) * 0.92 - 10.0;
	}

	paths.push(data);
	Some((paths, (advance + 24.0) * scale, 1200.0 * scale))
}
