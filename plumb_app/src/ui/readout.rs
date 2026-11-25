//! The readout: the header of a claim.
//!
//! It sits above the dials and stays put while they scroll. It holds a 64 px bob that follows
//! the live reading, a verdict chip, the metric with its unit, and one sentence. The sentence
//! changes with what the person has done to the dials, in four states, and every string has a
//! mirror for a claim that **breaks** as reported, where the dials try to **save** it.
//!
//! The words are Plumb's: "under these assumptions", "beyond the measured range", "inside
//! what's possible". The readout never says a claim is false or wrong; it says how far reality
//! had to be pushed.

use std::sync::Arc;

use leptoskit::prelude::*;
use plumb_engine::Verdict;

use super::bob;
use super::bob::Lean;
use super::controls::ActionButton;
use super::controls::ButtonKind;
use super::ink;
use super::lettering;
use super::theme::Step;
use super::theme::Tone;
use super::theme::Weight;
use super::theme::classes;
use super::theme::color;
use super::verdict::verdict_chip;

/// What the person is trying to do with a claim.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Goal {
	/// The claim holds or is strained as reported: **try to break it**.
	Break,
	/// The claim breaks as reported: **try to save it**.
	Save,
}

impl Goal {
	/// The goal for a claim whose verdict at the reported values is `verdict`: a claim that
	/// breaks is saved, anything else is broken.
	#[must_use]
	pub const fn for_verdict(verdict: Verdict) -> Self {
		match verdict {
			Verdict::Breaks => Self::Save,
			_ => Self::Break,
		}
	}

	/// The verdict the person is trying to reach.
	#[must_use]
	pub const fn target(self) -> Verdict {
		match self {
			Self::Break => Verdict::Breaks,
			Self::Save => Verdict::Holds,
		}
	}

	/// The heading over the dials.
	#[must_use]
	pub const fn heading(self) -> &'static str {
		match self {
			Self::Break => "Try to break it",
			Self::Save => "Try to save it",
		}
	}

	/// The sentence under the heading.
	#[must_use]
	pub const fn instruction(self) -> &'static str {
		match self {
			Self::Break => "Push the dials until the claim fails. The globe follows.",
			Self::Save => "As reported, it breaks. Find what would have to be true for it to hold.",
		}
	}

	/// What the person found when it flipped, in the Flipped state.
	#[must_use]
	pub const fn inside_title(self) -> &'static str {
		match self {
			Self::Break => "You broke it inside what's possible.",
			Self::Save => "You made it hold inside what's possible.",
		}
	}

	/// What the person found when it flipped only past the edge.
	#[must_use]
	pub const fn past_edge_title(self) -> &'static str {
		match self {
			Self::Break => "You broke it, but only past the edge.",
			Self::Save => "It holds, but only past the edge.",
		}
	}

	/// The label of the primary button after a flip inside what's possible.
	#[must_use]
	pub const fn save_label(self) -> &'static str {
		match self {
			Self::Break => "Save this break to the case",
			Self::Save => "Save this fix to the case",
		}
	}

	/// What known physics says once the flip is past the edge: the reported account still
	/// stands, or still breaks.
	#[must_use]
	pub const fn known_physics(self) -> &'static str {
		match self {
			Self::Break => "Under known physics, the reported account holds.",
			Self::Save => "Under known physics, the reported account still breaks.",
		}
	}
}

/// Which of the readout's four states a claim is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadoutState {
	/// At the reported values: nothing has been moved.
	AtReported,
	/// Moved, but the verdict has not reached the goal.
	Pushed,
	/// The verdict reached the goal and every dial that moved is inside what's possible.
	FlippedInside,
	/// The verdict reached the goal, but a dial that moved is past the edge.
	FlippedPastEdge,
}

impl ReadoutState {
	/// The state for a claim `goal`, whose verdict is `verdict` now. `moved` is whether any
	/// dial differs from reported; `moved_past_edge` is whether any moved dial is beyond its
	/// possible zone.
	#[must_use]
	pub fn classify(goal: Goal, verdict: Verdict, moved: bool, moved_past_edge: bool) -> Self {
		match (moved, verdict == goal.target(), moved_past_edge) {
			(false, ..) => Self::AtReported,
			(true, false, _) => Self::Pushed,
			(true, true, false) => Self::FlippedInside,
			(true, true, true) => Self::FlippedPastEdge,
		}
	}

	/// Whether the person has moved a dial.
	#[must_use]
	pub const fn is_moved(self) -> bool {
		!matches!(self, Self::AtReported)
	}
}

/// Everything the readout shows.
#[derive(Clone, Debug, PartialEq)]
pub struct ReadoutModel {
	/// Break it or save it.
	pub goal: Goal,
	/// Which state the claim is in.
	pub state: ReadoutState,
	/// The verdict now.
	pub verdict: Verdict,
	/// How far the bob leans and swings.
	pub lean: Lean,
	/// The reading, such as "1.07" or "+212".
	pub metric: String,
	/// What the reading measures, such as "thrust ÷ weight".
	pub unit: String,
	/// The one sentence. The first line of the explanation.
	pub headline: String,
	/// The rest: what moved and what would settle it. Empty while nothing has flipped.
	pub detail: Option<String>,
}

impl ReadoutModel {
	/// A readout in the AtReported or Pushed state: one sentence about where the claim breaks or
	/// holds, such as "It only breaks if the engines made 37% less thrust than reported, beyond
	/// the measured range."
	#[must_use]
	pub fn pushing(
		goal: Goal,
		state: ReadoutState,
		verdict: Verdict,
		lean: Lean,
		metric: &str,
		unit: &str,
		sentence: &str,
	) -> Self {
		Self {
			goal,
			state,
			verdict,
			lean,
			metric: metric.to_owned(),
			unit: unit.to_owned(),
			headline: sentence.to_owned(),
			detail: None,
		}
	}

	/// A flip inside what's possible. `moved` says what moved ("The crosswind was 20 km/h
	/// stronger than reported") and `settle` what evidence would settle it ("the tower's wind
	/// log for the minute of the catch").
	#[must_use]
	pub fn flipped_inside(
		goal: Goal,
		verdict: Verdict,
		lean: Lean,
		metric: &str,
		unit: &str,
		moved: &str,
		settle: &str,
	) -> Self {
		Self {
			goal,
			state: ReadoutState::FlippedInside,
			verdict,
			lean,
			metric: metric.to_owned(),
			unit: unit.to_owned(),
			headline: goal.inside_title().to_owned(),
			detail: Some(format!(
				"That is real uncertainty, not a mistake in the report. {moved}. What would settle it: {settle}."
			)),
		}
	}

	/// A flip only past the edge. `past_edge` names the dials that are beyond their range
	/// ("Thrust per engine is beyond the measured range").
	#[must_use]
	pub fn flipped_past_edge(
		goal: Goal,
		verdict: Verdict,
		lean: Lean,
		metric: &str,
		unit: &str,
		past_edge: &str,
	) -> Self {
		Self {
			goal,
			state: ReadoutState::FlippedPastEdge,
			verdict,
			lean,
			metric: metric.to_owned(),
			unit: unit.to_owned(),
			headline: goal.past_edge_title().to_owned(),
			detail: Some(format!("{past_edge}. {}", goal.known_physics())),
		}
	}
}

/// The readout. `on_save` is the primary button after a flip inside what's possible; `on_reset`
/// puts every dial back at its reported value.
#[component]
pub fn Readout(
	model: ReadoutModel,
	on_save: impl Fn() + Send + Sync + 'static,
	on_reset: impl Fn() + Send + Sync + 'static,
) -> Element {
	let found = model.state == ReadoutState::FlippedInside;

	let text = View()
		.class("flex-1 gap-1")
		.child(
			View()
				.class("flex-row flex-wrap items-center gap-1.5")
				.child(verdict_chip(model.verdict, model.state.is_moved(), false))
				.child(
					View()
						.class("relative px-1")
						.test_id("readout-metric")
						.child(lettering::lettering(model.metric, 27, color::INK)),
				)
				.child(Text(model.unit).class(classes(&[Step::Xs.class(), Tone::Ink2.class()]))),
		)
		.child(
			Text(model.lean.caption(model.verdict))
				.class(classes(&[Step::Xs.class(), Tone::Ink2.class()])),
		);

	let mut explanation = View().class("gap-1").child(
		Text(model.headline)
			.class(classes(&[
				"text-xs min-[760px]:text-sm",
				if found {
					Weight::Semibold.class()
				} else {
					Weight::Normal.class()
				},
				Tone::Ink.class(),
			]))
			.test_id("readout-headline"),
	);
	if let Some(detail) = model.detail {
		explanation = explanation.child(
			Text(detail)
				.class(classes(&[
					"text-xs min-[760px]:text-sm",
					Tone::Ink2.class(),
				]))
				.test_id("readout-detail"),
		);
	}

	let on_reset = Arc::new(on_reset);
	let compact_reset = matches!(
		model.state,
		ReadoutState::Pushed | ReadoutState::FlippedPastEdge
	);
	let actions = match model.state {
		ReadoutState::AtReported => None,
		ReadoutState::FlippedInside => {
			Some(
				View()
					.class("flex-row gap-2 pt-2")
					.child(
						ActionButton(
							model.goal.save_label().into(),
							ButtonKind::Primary,
							true,
							on_save,
						)
						.class("flex-1")
						.test_id("readout-save"),
					)
					.child({
						let reset = Arc::clone(&on_reset);
						ActionButton("Reset".into(), ButtonKind::Secondary, true, move || reset())
							.test_id("readout-reset")
					}),
			)
		}
		ReadoutState::Pushed | ReadoutState::FlippedPastEdge => {
			Some(View().class("flex-row").child({
				let reset = Arc::clone(&on_reset);
				ActionButton(
					"Back to reported".into(),
					ButtonKind::Quiet,
					true,
					move || reset(),
				)
				.test_id("readout-reset")
			}))
		}
	};

	View()
		.class(if model.state.is_moved() {
			"relative gap-1 px-2 py-1.5 min-[760px]:gap-2 min-[760px]:p-3"
		} else {
			"relative gap-2 p-2"
		})
		.test_id("readout")
		.child(if model.state.is_moved() {
			ink::dashed_slip()
		} else {
			ink::frame(390.0, 180.0, ink::NOTE, 739, None)
		})
		.children(model.state.is_moved().then(|| {
			View()
				.class("flex-row items-center justify-between gap-2")
				.child(Text("Your push").class(classes(&[Step::Xs.class(), Tone::Ink.class()])))
				.children(compact_reset.then(|| actions.clone()).flatten())
		}))
		.child(
			View()
				.class("flex-row items-center gap-2")
				.aria_live(leptoskit::native::Live::Polite)
				.child(
					bob::bob(model.verdict, 67, Some(model.lean), model.state.is_moved())
						.class("min-[760px]:hidden"),
				)
				.child(
					bob::bob(model.verdict, 96, Some(model.lean), model.state.is_moved())
						.class("hidden min-[760px]:flex"),
				)
				.child(text),
		)
		.child(explanation)
		.children((!compact_reset).then_some(actions).flatten())
}

#[cfg(test)]
mod tests {
	use std::sync::atomic::AtomicUsize;
	use std::sync::atomic::Ordering;

	use leptoskit::native::Role;
	use leptoskit_testing::Finder;
	use leptoskit_testing::Queries;
	use leptoskit_testing::WidgetTester;

	use super::*;

	fn mounted(model: ReadoutModel) -> (WidgetTester, Arc<AtomicUsize>, Arc<AtomicUsize>) {
		let saves = Arc::new(AtomicUsize::new(0));
		let resets = Arc::new(AtomicUsize::new(0));
		let (s, r) = (Arc::clone(&saves), Arc::clone(&resets));
		let tester = WidgetTester::new(
			move || {
				let (s, r) = (Arc::clone(&s), Arc::clone(&r));
				Readout(
					model.clone(),
					move || {
						s.fetch_add(1, Ordering::SeqCst);
					},
					move || {
						r.fetch_add(1, Ordering::SeqCst);
					},
				)
			},
			390.0,
			400.0,
		)
		.expect("the readout lays out");
		(tester, saves, resets)
	}

	fn at_reported() -> ReadoutModel {
		ReadoutModel::pushing(
			Goal::Break,
			ReadoutState::AtReported,
			Verdict::Holds,
			Lean::resting(Verdict::Holds),
			"1.07",
			"thrust ÷ weight",
			"It only breaks if the engines made 37% less thrust than reported, beyond the measured range.",
		)
	}

	#[test]
	fn the_states_are_classified_from_what_moved_and_where_the_verdict_is() {
		use ReadoutState::*;
		let c = ReadoutState::classify;
		assert_eq!(c(Goal::Break, Verdict::Holds, false, false), AtReported);
		assert_eq!(c(Goal::Break, Verdict::Strained, true, false), Pushed);
		assert_eq!(c(Goal::Break, Verdict::Breaks, true, false), FlippedInside);
		assert_eq!(c(Goal::Break, Verdict::Breaks, true, true), FlippedPastEdge);
		// A claim that breaks as reported mirrors: the goal is Holds.
		assert_eq!(c(Goal::Save, Verdict::Breaks, true, false), Pushed);
		assert_eq!(c(Goal::Save, Verdict::Holds, true, false), FlippedInside);
		assert_eq!(c(Goal::Save, Verdict::Holds, true, true), FlippedPastEdge);
		// Pushed without reaching the goal is never "past the edge".
		assert_eq!(c(Goal::Break, Verdict::Holds, true, true), Pushed);
	}

	#[test]
	fn the_goal_follows_the_verdict_at_the_reported_values() {
		assert_eq!(Goal::for_verdict(Verdict::Holds), Goal::Break);
		assert_eq!(Goal::for_verdict(Verdict::Strained), Goal::Break);
		assert_eq!(Goal::for_verdict(Verdict::Breaks), Goal::Save);
		assert_eq!(Goal::Break.heading(), "Try to break it");
		assert_eq!(Goal::Save.heading(), "Try to save it");
	}

	#[test]
	fn at_reported_it_shows_the_bob_chip_metric_and_one_sentence_with_no_buttons() {
		let (tester, ..) = mounted(at_reported());
		tester.find(&Finder::label("Holds")).expect("the chip");
		assert_eq!(
			tester
				.find(&Finder::label("1.07"))
				.expect("metric")
				.props
				.accessibility_label
				.as_deref(),
			Some("1.07")
		);
		tester.get_by_text("thrust ÷ weight").expect("the unit");
		tester
			.get_by_text(
				"It only breaks if the engines made 37% less thrust than reported, beyond the measured range.",
			)
			.expect("the sentence");
		assert!(
			tester
				.query_by_role(Role::Button, "Reset")
				.expect("one query")
				.is_none()
		);
	}

	#[test]
	fn pushed_offers_a_way_back_and_not_a_save() {
		let mut model = at_reported();
		model.state = ReadoutState::Pushed;
		model.verdict = Verdict::Strained;
		model.headline = "Still strained. It only breaks if the crosswind was 20 km/h stronger than reported. That is still possible, so the uncertainty is real.".into();
		let (mut tester, saves, resets) = mounted(model);
		tester
			.find(&Finder::label("Strained"))
			.expect("the chip follows the verdict");
		assert!(
			tester
				.query_by_role(Role::Button, "Save this break to the case")
				.expect("one query")
				.is_none()
		);
		tester
			.tap(&Finder::aria_role(Role::Button, "Back to reported"))
			.expect("back to reported");
		assert_eq!(resets.load(Ordering::SeqCst), 1);
		assert_eq!(saves.load(Ordering::SeqCst), 0);
	}

	#[test]
	fn flipped_inside_names_what_moved_and_what_would_settle_it() {
		let model = ReadoutModel::flipped_inside(
			Goal::Break,
			Verdict::Breaks,
			Lean::resting(Verdict::Breaks),
			"2.1",
			"m catch margin",
			"The crosswind was 20 km/h stronger than reported",
			"the tower's wind log for the minute of the catch",
		);
		let (mut tester, saves, resets) = mounted(model);
		tester
			.get_by_text("You broke it inside what's possible.")
			.expect("title");
		tester
			.get_by_text("That is real uncertainty, not a mistake in the report. The crosswind was 20 km/h stronger than reported. What would settle it: the tower's wind log for the minute of the catch.")
			.expect("detail");
		tester
			.tap(&Finder::aria_role(
				Role::Button,
				"Save this break to the case",
			))
			.expect("save");
		tester
			.tap(&Finder::aria_role(Role::Button, "Reset"))
			.expect("reset");
		assert_eq!(
			(saves.load(Ordering::SeqCst), resets.load(Ordering::SeqCst)),
			(1, 1)
		);
	}

	#[test]
	fn flipped_past_the_edge_says_the_reported_account_stands() {
		let model = ReadoutModel::flipped_past_edge(
			Goal::Break,
			Verdict::Breaks,
			Lean::resting(Verdict::Breaks),
			"0.79",
			"thrust ÷ weight",
			"Thrust per engine is beyond the measured range",
		);
		let (tester, ..) = mounted(model);
		tester
			.get_by_text("You broke it, but only past the edge.")
			.expect("title");
		tester
			.get_by_text("Thrust per engine is beyond the measured range. Under known physics, the reported account holds.")
			.expect("detail");
		assert!(
			tester
				.query_by_role(Role::Button, "Save this break to the case")
				.expect("one query")
				.is_none()
		);
		tester
			.get_by_role(Role::Button, "Back to reported")
			.expect("a way back");
	}

	#[test]
	fn a_claim_that_breaks_mirrors_every_string() {
		let model = ReadoutModel::flipped_inside(
			Goal::Save,
			Verdict::Holds,
			Lean::resting(Verdict::Holds),
			"+212",
			"m/s to spare",
			"The ship was going 40 m/s faster than tracked",
			"independent radar tracking of the ship at release",
		);
		let (tester, ..) = mounted(model);
		tester
			.get_by_text("You made it hold inside what's possible.")
			.expect("the mirror of 'You broke it'");
		tester
			.get_by_role(Role::Button, "Save this fix to the case")
			.expect("mirrored save");
		let past = ReadoutModel::flipped_past_edge(
			Goal::Save,
			Verdict::Holds,
			Lean::resting(Verdict::Holds),
			"+3",
			"m/s to spare",
			"Speed at release is beyond what the ship could reach",
		);
		let (tester, ..) = mounted(past);
		tester
			.get_by_text("It holds, but only past the edge.")
			.expect("mirrored title");
		tester
			.get_by_text("Speed at release is beyond what the ship could reach. Under known physics, the reported account still breaks.")
			.expect("mirrored detail");
	}

	#[test]
	fn the_readout_never_uses_the_words_plumb_avoids() {
		let banned = [
			"debunked",
			"fake",
			"hoax",
			"false",
			"lie",
			"misinformation",
			"disinformation",
			"conspiracy",
			"fact-check",
			"proven",
			"obviously",
			"actually",
			"experts agree",
			"ruled out",
			"wrong",
			"you're right",
		];
		for goal in [Goal::Break, Goal::Save] {
			let strings = [
				goal.heading(),
				goal.instruction(),
				goal.inside_title(),
				goal.past_edge_title(),
				goal.save_label(),
				goal.known_physics(),
			];
			for string in strings {
				let lower = string.to_lowercase();
				for word in banned {
					assert!(!lower.contains(word), "{string:?} contains {word:?}");
				}
			}
		}
	}
}

/// Keeps the computed baseline visible alongside a reader's push.
#[component]
pub fn ReportedFinding(verdict: Verdict, metric: String) -> Element {
	View()
		.class("flex-row flex-wrap items-center gap-2")
		.child(Text("As reported").class(classes(&[Step::Xs.class(), Tone::Ink.class()])))
		.child(verdict_chip(verdict, false, false))
		.child(Text(metric).class(classes(&[Step::Sm.class(), Tone::Ink.class()])))
}
