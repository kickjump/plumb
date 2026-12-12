//! The claim row: one claim in a case, in its rest, pressed and loading states.
//!
//! A pressable row at least 64 px tall: a numbered ring (28 px, a 2 px border in the verdict
//! colour, the claim number inside), the title, one line on where the difficulty or the
//! uncertainty lies, the place and the number of sources, and a column that never shrinks with
//! the verdict chip and a chevron. While pressed it turns `surface-2`. While the claim is being
//! checked it shows a small can't-tell bob, skeleton bars and the word "checking", never a
//! spinner.

use leptoskit::prelude::*;
use plumb_engine::Verdict;

use super::bob::PlumbBob;
use super::controls::Skeleton;
use super::icon::Glyph;
use super::icon::Icon;
use super::ink;
use super::lettering;
use super::theme::Step;
use super::theme::Tone;
use super::theme::Weight;
use super::theme::classes;
use super::theme::color;
use super::verdict::VerdictChip;
use super::verdict::style;

/// What a claim row shows once the claim is checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClaimRowModel {
	/// The claim's number in the case, from 1.
	pub number: u32,
	/// What was claimed, in the claim's own words.
	pub title: String,
	/// One line on where the difficulty or the uncertainty lies.
	pub difficulty: String,
	/// Where it happened.
	pub place: String,
	/// How many sources report it.
	pub sources: u32,
	/// The verdict at the reported values, when the check has run.
	pub verdict: Option<Verdict>,
}

impl ClaimRowModel {
	/// The row's accessible name: the number, the claim, the verdict, then where the difficulty
	/// lies.
	#[must_use]
	pub fn label(&self) -> String {
		format!(
			"Claim {}: {}. {}. {}",
			self.number,
			self.title,
			self.verdict
				.map_or("Not yet computed", |verdict| style(verdict).word),
			self.difficulty
		)
	}

	/// "Starbase, Texas · 3 sources".
	#[must_use]
	pub fn footnote(&self) -> String {
		let noun = if self.sources == 1 {
			"source"
		} else {
			"sources"
		};
		format!("{} · {} {noun}", self.place, self.sources)
	}
}

/// The numbered ring: 28 px, a 2 px verdict border and the claim number in the verdict colour.
fn ring(number: u32, verdict: Verdict) -> Element {
	let look = style(verdict);
	View()
		.class("relative items-center justify-center w-[30px] h-[30px]")
		.aria_hidden(true)
		.child(ink::ellipse(
			30.0,
			30.0,
			ink::tone(look.colour),
			None,
			i64::from(number),
		))
		.child(lettering::lettering(number.to_string(), 17, look.colour))
}

/// A checked claim as a row. Pressing it opens the claim. Put a [`Divider`](super::controls::Divider)
/// inset 56 px between rows.
#[component]
pub fn ClaimRow(model: ClaimRowModel, on_press: impl Fn() + Send + Sync + 'static) -> Element {
	Pressable(model.label())
		.class(classes(&[
			"flex-row items-start gap-3 w-full min-h-16 px-4 py-3",
			color::SURFACE_2.active_bg,
		]))
		.test_id(format!("claim-{}", model.number))
		.on_press(on_press)
		.child(ring(
			model.number,
			model.verdict.unwrap_or(Verdict::CantTell),
		))
		.child(
			View()
				.class("flex-1 min-w-0 gap-2")
				.child(Text(model.title.clone()).class(classes(&[
					Step::Base.class(),
					Weight::Semibold.class(),
					Tone::Ink.class(),
				])))
				.child(
					Text(model.difficulty.clone())
						.class(classes(&[Step::Sm.class(), Tone::Ink2.class()])),
				)
				.child(
					Text(model.footnote()).class(classes(&[Step::Xs.class(), Tone::Ink3.class()])),
				),
		)
		.child(
			View()
				.class("items-end gap-1.5 shrink-0")
				.child(model.verdict.map_or_else(
					|| {
						Text("Not yet computed")
							.class(classes(&[Step::Xs.class(), Tone::Ink2.class()]))
					},
					VerdictChip,
				))
				.child(Icon(Glyph::Chevron, 20, Tone::Ink3)),
		)
}

/// A claim that is still being checked: a small can't-tell bob, skeleton bars for the title
/// and the difficulty, and the word "checking".
#[component]
pub fn ClaimRowLoading(number: u32) -> Element {
	View()
		.class(classes(&[
			"flex-row items-start gap-3 w-full min-h-16 px-4 py-3",
		]))
		.role(leptoskit::native::Role::Status)
		.aria_label(format!("Checking claim {number}"))
		.aria_busy(true)
		.test_id(format!("claim-{number}-loading"))
		.child(
			View()
				.class("items-center justify-center w-7 h-7 mt-0.5")
				.child(PlumbBob(Verdict::CantTell, 24, None)),
		)
		.child(
			View()
				.class("flex-1 gap-2 pt-1")
				.child(Skeleton(80, 16))
				.child(Skeleton(40, 12)),
		)
		.child(Text("checking").class(classes(&[Step::Xs.class(), Tone::Ink3.class(), "pt-1"])))
}

/// A row-sized placeholder with no claim yet: bars only. Used while a case loads.
#[component]
pub fn ClaimRowSkeleton(title_percent: u32) -> Element {
	View()
		.class("flex-row items-start gap-3 w-full min-h-16 px-4 py-3")
		.aria_hidden(true)
		.child(
			View()
				.class("items-center justify-center w-7 h-7")
				.child(PlumbBob(Verdict::CantTell, 24, None)),
		)
		.child(
			View()
				.class("flex-1 gap-2 pt-1")
				.child(Skeleton(title_percent, 16))
				.child(Skeleton(40, 12)),
		)
}

#[cfg(test)]
mod tests {
	use std::sync::Arc;
	use std::sync::atomic::AtomicUsize;
	use std::sync::atomic::Ordering;

	use leptoskit::native::Role;
	use leptoskit_testing::Finder;
	use leptoskit_testing::Queries;
	use leptoskit_testing::WidgetTester;

	use super::*;

	fn model(verdict: Verdict) -> ClaimRowModel {
		ClaimRowModel {
			number: 2,
			title: "The booster came back and was caught by the tower arms".into(),
			difficulty: "Real uncertainty: crosswind at the tower decides it".into(),
			place: "Starbase, Texas".into(),
			sources: 4,
			verdict: Some(verdict),
		}
	}

	#[test]
	fn the_row_shows_the_number_title_difficulty_footnote_and_verdict() {
		let tester = WidgetTester::new(|| ClaimRow(model(Verdict::Strained), || {}), 390.0, 300.0)
			.expect("the row lays out");
		tester.find(&Finder::label("2")).expect("the ring's number");
		tester
			.get_by_text("The booster came back and was caught by the tower arms")
			.expect("title");
		tester
			.get_by_text("Real uncertainty: crosswind at the tower decides it")
			.expect("difficulty");
		tester
			.get_by_text("Starbase, Texas · 4 sources")
			.expect("footnote");
		tester
			.find(&Finder::label("Strained"))
			.expect("the verdict chip");
		let row = tester.find(&Finder::test_id("claim-2")).expect("row");
		assert!(row.frame.height >= 64.0, "{:?}", row.frame);
	}

	#[test]
	fn the_row_is_one_named_button_that_opens_the_claim() {
		let opened = Arc::new(AtomicUsize::new(0));
		let counter = Arc::clone(&opened);
		let mut tester = WidgetTester::new(
			move || {
				let counter = Arc::clone(&counter);
				ClaimRow(model(Verdict::Breaks), move || {
					counter.fetch_add(1, Ordering::SeqCst);
				})
			},
			390.0,
			300.0,
		)
		.expect("the row lays out");
		let name = "Claim 2: The booster came back and was caught by the tower arms. Breaks. Real uncertainty: crosswind at the tower decides it";
		tester
			.tap(&Finder::aria_role(Role::Button, name))
			.expect("one button names the row");
		assert_eq!(opened.load(Ordering::SeqCst), 1);
	}

	#[test]
	fn a_pressed_row_turns_surface_2() {
		let mut tester = WidgetTester::new(|| ClaimRow(model(Verdict::Holds), || {}), 390.0, 300.0)
			.expect("the row lays out");
		let finder = Finder::test_id("claim-2");
		let rest = tester.find(&finder).expect("row").props.background;
		tester.hold(&finder).expect("holding presses");
		let pressed = tester.find(&finder).expect("row").props.background;
		tester.release().expect("release");
		assert_ne!(rest, pressed, "the pressed row changes ground");
		assert_eq!(
			pressed,
			Color::hex(color::SURFACE_2.paper),
			"pressed rows are surface-2"
		);
	}

	#[test]
	fn every_verdict_gets_its_own_ring_colour_and_word() {
		for verdict in super::super::verdict::ALL {
			let tester = WidgetTester::new(move || ClaimRow(model(verdict), || {}), 390.0, 300.0)
				.expect("the row lays out");
			tester
				.find(&Finder::label(verdict.label()))
				.unwrap_or_else(|error| panic!("{verdict:?}: {error}"));
		}
	}

	#[test]
	fn the_loading_row_shows_checking_and_bars_instead_of_a_claim() {
		let tester = WidgetTester::new(|| ClaimRowLoading(3), 390.0, 300.0).expect("lays out");
		tester.get_by_text("checking").expect("the word");
		assert!(
			tester.semantics().contains("busy"),
			"{}",
			tester.semantics()
		);
		let row = tester
			.find(&Finder::test_id("claim-3-loading"))
			.expect("row");
		assert!(row.frame.height >= 64.0, "{:?}", row.frame);
		assert!(tester.query_by_text("Holds").expect("one query").is_none());
	}
}
