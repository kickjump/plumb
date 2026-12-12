//! How a verdict looks: its word, its colours, and the chip that carries them.
//!
//! The engine's [`Verdict`] is the only verdict type. A verdict always shows a word and always a
//! bob shape, so the colours never carry the meaning alone. Verdict colours are reserved for
//! verdicts, and for "fits" and "doesn't fit".

use leptoskit::prelude::*;
use plumb_engine::Verdict;

use super::bob::PlumbBob;
use super::theme::Token;
use super::theme::Tone;
use super::theme::classes;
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
	let look = style(verdict);
	let edge = if pushed { look.colour } else { look.wash };
	View()
		.class(classes(&[
			"flex-row items-center self-start h-7 gap-1 rounded-[14px] px-2 border",
			look.wash.bg,
			edge.border,
		]))
		.test_id("verdict-chip")
		.children(with_bob.then(|| PlumbBob(verdict, 20, None)))
		.child(Text(look.word).aria_label(look.word).class(classes(&[
			"text-[13px] leading-4 font-semibold",
			look.colour.text,
		])))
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
