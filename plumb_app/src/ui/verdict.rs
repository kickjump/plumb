//! How a verdict looks: its word, its colours, and the chip that carries them.
//!
//! The engine's [`Verdict`] is the only verdict type. A verdict always shows a word and always a
//! bob shape, so the colours never carry the meaning alone. Verdict colours are reserved for
//! verdicts, and for "fits" and "doesn't fit".

use leptoskit::prelude::*;
use leptoskit_skribble::ink::layer;
use leptoskit_skribble::skribble_core::InkDrawing;
use leptoskit_skribble::skribble_core::InkScaling;
use plumb_engine::Verdict;

use super::bob::PlumbBob;
use super::ink;
use super::lettering;
use super::theme::Token;
use super::theme::Tone;
use super::theme::color;

/// The words and colours of one verdict.
#[derive(Clone, Copy, Debug)]
pub struct VerdictStyle {
	/// The word people read: Holds, Strained, Breaks, or Can't tell.
	pub word: &'static str,
	/// The ink for text in the verdict's colour.
	pub tone: Tone,
	/// The verdict colour.
	pub colour: Token,
	/// The chip ground.
	pub wash: Token,
}

/// The style of `verdict`.
#[must_use]
pub const fn style(verdict: Verdict) -> VerdictStyle {
	match verdict {
		Verdict::Holds => {
			VerdictStyle {
				word: "Holds",
				tone: Tone::Holds,
				colour: color::HOLDS,
				wash: color::HOLDS_WASH,
			}
		}
		Verdict::Strained => {
			VerdictStyle {
				word: "Strained",
				tone: Tone::Strained,
				colour: color::STRAINED,
				wash: color::STRAINED_WASH,
			}
		}
		Verdict::Breaks => {
			VerdictStyle {
				word: "Breaks",
				tone: Tone::Breaks,
				colour: color::BREAKS,
				wash: color::BREAKS_WASH,
			}
		}
		Verdict::CantTell => {
			VerdictStyle {
				word: "Can't tell",
				tone: Tone::Unknown,
				colour: color::UNKNOWN,
				wash: color::UNKNOWN_WASH,
			}
		}
	}
}

/// Every verdict, in the order the design lists them.
pub const ALL: [Verdict; 4] = [
	Verdict::Holds,
	Verdict::Strained,
	Verdict::Breaks,
	Verdict::CantTell,
];

/// A verdict as a chip: a 28 px pill with a small bob and the word.
///
/// A chip is never a button; the row around it is.
#[component]
pub fn VerdictChip(verdict: Verdict) -> Element {
	verdict_chip(verdict, false, true)
}

pub(super) fn verdict_chip(verdict: Verdict, pushed: bool, with_bob: bool) -> Element {
	ink::cached(format!("stamp/{verdict:?}/{pushed}/{with_bob}"), || {
		draw_chip(verdict, pushed, with_bob)
	})
}

const SWIPE: &str = "M1 8Q5 4 17 4Q52 1 83 3L97 5L99 9L97 14L100 17L95 23Q73 26 36 25L9 25L2 23L4 19L0 17L3 12Z M4 26Q33 27 75 26L94 25L83 28L23 28Z";

fn draw_chip(verdict: Verdict, pushed: bool, with_bob: bool) -> Element {
	let look = style(verdict);
	let accent = ink::tone(look.wash);
	let unknown = verdict == Verdict::CantTell;
	let mut swipe = InkDrawing::new(100.0, 28.0, InkScaling::Stretch);
	if unknown {
		swipe.push_fill("M2 4L97 3L99 24L1 25Z".into(), ink::THEME.paper());
		let outline = "M2 4L10 4M15 4L23 4M28 4L36 4M41 4L49 4M54 4L62 4M67 4L75 4M80 4L88 4M93 4L97 4M98 8L98 15M98 20L98 25M93 25L85 25M80 25L72 25M67 25L59 25M54 25L46 25M41 25L33 25M28 25L20 25M15 25L7 25M2 25L2 20M2 15L2 8";
		swipe.push_stroke(outline.into(), ink::THEME.ink(), ink::NOTE);
	} else if pushed {
		let faint = |mut colour: leptoskit_skribble::colorway::Rgba| {
			colour.alpha = 55;
			colour
		};
		swipe.push_fill(
			SWIPE.into(),
			leptoskit_skribble::Tone {
				light: faint(accent.light),
				dark: faint(accent.dark),
			},
		);
		let hatching = (0..17)
			.map(|i| {
				let x = 5.0 + f64::from(i) * 5.0;
				format!("M{x:.1} 22L{:.1} 6", x + 8.0)
			})
			.collect();
		swipe.push_stroke(hatching, accent, 2.3);
		swipe.push_stroke("M8 25Q44 28 88 25".into(), accent, 1.0);
	} else {
		swipe.push_fill(SWIPE.into(), accent);
		swipe.push_stroke(
			"M3 7Q31 4 62 4M57 25Q81 25 97 22".into(),
			ink::THEME.paper(),
			0.8,
		);
	}

	let name = if pushed || unknown {
		color::INK
	} else {
		color::SWIPE_INK
	};
	let word = if pushed && !unknown {
		lettering::haloed(look.word.into(), 18, name)
	} else {
		lettering::lettering(look.word.into(), 18, name)
	};
	View()
		.class("flex-row items-center self-start h-7 gap-1")
		.test_id("verdict-chip")
		.children(with_bob.then(|| PlumbBob(verdict, 24, None)))
		.child(
			View()
				.class("relative items-center justify-center h-7 px-2")
				.child(layer(&swipe))
				.child(word),
		)
}

#[cfg(test)]
mod tests {
	use leptoskit_testing::Finder;
	use leptoskit_testing::WidgetTester;

	use super::*;

	#[test]
	fn each_verdict_has_its_own_word() {
		let words: Vec<_> = ALL.iter().map(|verdict| style(*verdict).word).collect();
		assert_eq!(words, ["Holds", "Strained", "Breaks", "Can't tell"]);
		// The engine's own label agrees, so the words cannot drift.
		for verdict in ALL {
			assert_eq!(style(verdict).word, verdict.label());
		}
	}

	#[test]
	fn the_chip_shows_the_word_for_each_verdict() {
		for verdict in ALL {
			let tester = WidgetTester::new(move || VerdictChip(verdict), 390.0, 200.0)
				.expect("the chip lays out");
			tester
				.find(&Finder::label(verdict.label()))
				.unwrap_or_else(|error| panic!("{verdict:?}: {error}"));
		}
	}

	#[test]
	fn the_chip_is_28_pixels_tall_and_names_nothing_but_its_word() {
		let tester = WidgetTester::new(|| VerdictChip(Verdict::Strained), 390.0, 200.0)
			.expect("the chip lays out");
		let chip = tester
			.find(&Finder::test_id("verdict-chip"))
			.expect("the chip has a test id");
		assert!((chip.frame.height - 28.0).abs() < 0.5, "{:?}", chip.frame);
		// The bob is decorative; the semantics tree reads the word once.
		let semantics = tester.semantics();
		assert_eq!(semantics.matches("Strained").count(), 1, "{semantics}");
	}
}
