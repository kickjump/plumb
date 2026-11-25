//! The dial: push one assumption and watch the claim respond.
//!
//! Top to bottom: the name and current value; the status line; the track, with a `−` stepper,
//! 24 tappable segments and a `+` stepper; and the presets. Tapping a segment sets the value to
//! that segment's centre, so the dial needs no tap coordinates and works the same on every
//! platform. Dragging along the track is a web-only enhancement the kit does not need.
//!
//! The track is a `slider` for assistive technology and takes the arrow keys. The segments
//! beside it are named and tappable but out of the tab order, so a keyboard has one stop.
//!
//! All logic lives in [`DialState`]; this file only draws it.

use std::sync::Arc;

use leptoskit::native::Role;
use leptoskit::prelude::*;
use leptoskit_skribble::ink::layer;
use leptoskit_skribble::skribble_core::InkDrawing;
use leptoskit_skribble::skribble_core::InkScaling;
use plumb_engine::Verdict;

use super::bob;
use super::dial_state::DialState;
use super::dial_state::PresetKind;
use super::dial_state::SEGMENTS;
use super::icon::Glyph;
use super::icon::Icon;
use super::ink;
use super::theme::Radius;
use super::theme::Step;
use super::theme::Tone;
use super::theme::Weight;
use super::theme::classes;
use super::theme::color;
use super::verdict;

/// A 44 × 44 stepper on the end of the track.
fn stepper(
	glyph: Glyph,
	label: String,
	test_id: String,
	on_press: impl Fn() + Send + Sync + 'static,
) -> Element {
	Pressable(label)
		.class("items-center justify-center w-11 h-11")
		.test_id(test_id)
		.on_press(on_press)
		.child(
			View()
				.class("relative w-8 h-8 items-center justify-center")
				.child(ink::ellipse(32.0, 32.0, ink::THEME.ink(), None, 21))
				.child(Icon(glyph, 20, Tone::Ink)),
		)
}

fn preset_button(
	label: &str,
	name: &str,
	value: Option<String>,
	active: bool,
	busy: bool,
	on_press: impl Fn() + Send + Sync + 'static,
) -> Element {
	let fill = if active {
		color::SURFACE_2
	} else {
		color::SURFACE
	};
	Pressable(label)
		.class("relative min-h-11 px-2 py-1 justify-center items-center")
		.aria_pressed(active)
		.aria_busy(busy)
		.aria_description(value.clone().unwrap_or_default())
		.on_press(on_press)
		.child(ink::frame(
			108.0,
			46.0,
			ink::CONTROL,
			ink::seed(label),
			Some(ink::tone(fill)),
		))
		.child(Text(name).class(classes(&[Step::Sm.class(), Tone::Ink.class()])))
		.children(
			value.map(|value| Text(value).class(classes(&[Step::Xs.class(), Tone::Ink2.class()]))),
		)
}

/// The legend under "Try to break it": the reported tick, the possible zone and the beyond zone,
/// drawn as the dial draws them so the swatches differ in shape as well as colour.
#[component]
pub fn DialLegend() -> Element {
	let item = |swatch: Element, word: &str| {
		View()
			.class("flex-row items-center gap-1")
			.child(swatch)
			.child(Text(word).class(classes(&[Step::Xs.class(), Tone::Ink2.class()])))
	};
	let zone = |fill: super::theme::Token| {
		View().class(classes(&["w-3 h-3", Radius::Sm.class(), fill.bg]))
	};
	let legend = View()
		.class("flex-row flex-wrap items-center gap-x-3 gap-y-1")
		.test_id("dial-legend");
	legend.children(verdict::ALL.into_iter().map(|code| {
		let style = verdict::style(code);
		item(zone(style.wash), style.word)
	}))
}

/// The key a dial's track answers to: how many grid lines it moves, or `None` for any other key.
fn key_steps(key: &str) -> Option<i32> {
	match key {
		"ArrowRight" | "ArrowUp" => Some(1),
		"ArrowLeft" | "ArrowDown" => Some(-1),
		"PageUp" => Some(5),
		"PageDown" => Some(-5),
		_ => None,
	}
}

/// A dial over `state`. Taps, steps and presets write to the signal; the dial draws whatever it
/// holds. `id` prefixes every test id (`{id}-seg-3`, `{id}-plus`, `{id}-preset-limit`).
#[component]
pub fn Dial(state: RwSignal<DialState>, id: String) -> Element {
	dial(state, id, None)
}

/// A verdict evaluated at the exact value of one ruler stop.
#[derive(Clone, Copy)]
pub struct Sample {
	pub value: f64,
	pub verdict: Option<Verdict>,
}

/// Partial results of varying one input while holding the others fixed.
#[derive(Clone)]
pub struct Ruler {
	pub samples: Vec<Sample>,
	pub pending: bool,
	pub unavailable: bool,
}

impl Ruler {
	#[cfg(all(
		target_arch = "wasm32",
		any(
			feature = "native",
			all(feature = "hydrate", not(feature = "extension"))
		)
	))]
	pub fn checking() -> Self {
		Self {
			samples: Vec::new(),
			pending: true,
			unavailable: false,
		}
	}

	pub fn unavailable() -> Self {
		Self {
			samples: Vec::new(),
			pending: false,
			unavailable: true,
		}
	}

	fn message(&self) -> &'static str {
		if self.pending {
			"Checking verdicts… Unmarked settings have not been checked."
		} else if self.unavailable {
			"Verdict zones are unavailable here. The bracket shows the documented range."
		} else {
			"Each coloured mark is a checked setting. Unmarked values have no computed verdict."
		}
	}
}

fn ruler_ink(dial: &DialState, ruler: Option<&Ruler>) -> Element {
	use std::fmt::Write as _;
	let spec = dial.spec();
	let mut key = format!(
		"ruler/{}/{}/{}/{}/{}",
		spec.min, spec.max, spec.reported, spec.possible_low, spec.possible_high
	);
	for sample in ruler.into_iter().flat_map(|ruler| &ruler.samples) {
		let _ = write!(key, "/{}:{:?}", sample.value, sample.verdict);
	}
	ink::cached(key, || draw_ruler(dial, ruler))
}

fn draw_ruler(dial: &DialState, ruler: Option<&Ruler>) -> Element {
	let mut drawing = InkDrawing::new(300.0, 44.0, InkScaling::Stretch);
	let spec = dial.spec();
	let x = |value| 3.0 + 294.0 * spec.fraction(value);
	let low = x(spec.possible_low);
	let high = x(spec.possible_high);
	let mut hatching = String::new();
	for tick in (5..291).step_by(6).map(f64::from) {
		if tick + 4.0 < low || tick > high {
			hatching.push_str(&format!("M{tick} 40l4 -6"));
		}
	}
	drawing.push_stroke(hatching, ink::THEME.muted_ink(), 0.7);

	let checked = |index| {
		let value = dial.segment_value(index);
		ruler?
			.samples
			.iter()
			.find(|sample| sample.value.to_bits() == value.to_bits())?
			.verdict
	};
	let stop = |index| 2.8 + 294.4 * index as f64 / SEGMENTS as f64;
	for verdict in verdict::ALL {
		let mut fill = String::new();
		let mut start = None;
		for index in 0..=SEGMENTS {
			if index < SEGMENTS && checked(index) == Some(verdict) {
				start.get_or_insert(index);
			} else if let Some(first) = start.take() {
				fill.push_str(&format!(
					"M{:.2} 10.5H{:.2}V28.5H{:.2}Z",
					stop(first),
					stop(index),
					stop(first)
				));
			}
		}
		if !fill.is_empty() {
			drawing.push_fill(fill, ink::tone(verdict::style(verdict).wash));
		}
	}

	drawing.push_stroke(
		"M2 10Q75 9 148 10T298 10L298 29Q224 30 146 29T2 29Z".into(),
		ink::THEME.ink(),
		ink::CONTROL,
	);
	drawing.push_stroke(
		format!("M{low:.2} 35v5l{:.2} 0v-5", high - low),
		ink::THEME.muted_ink(),
		ink::NOTE,
	);
	drawing.push_stroke(
		format!("M{:.2} 3v28", x(spec.reported)),
		ink::THEME.ink(),
		ink::CONTROL,
	);
	layer(&drawing)
}

/// Handlers for a dial that drives a model and can search for a crossing.
#[derive(Clone)]
pub struct DialActions {
	pub changed: Arc<dyn Fn() + Send + Sync>,
	pub preset: Arc<dyn Fn(PresetKind) + Send + Sync>,
	pub flip_label: &'static str,
	pub finding: Option<PresetKind>,
	pub limit: String,
	pub flip: String,
	pub ruler: Option<Ruler>,
	pub verdict: Option<Verdict>,
}

/// A live dial with model-backed presets.
#[component]
pub fn LiveDial(state: RwSignal<DialState>, id: String, actions: DialActions) -> Element {
	dial(state, id, Some(actions))
}

fn update(
	state: RwSignal<DialState>,
	edit: impl FnOnce(&mut DialState) -> bool,
	actions: Option<&DialActions>,
) {
	let mut dial = state.get_untracked();
	if edit(&mut dial) {
		state.set(dial);
		if let Some(actions) = actions {
			(actions.changed)();
		}
	}
}

fn dial(state: RwSignal<DialState>, id: String, actions: Option<DialActions>) -> Element {
	let dial = state.get();
	let spec = dial.spec().clone();
	let status = dial.status();
	let label = spec.label.clone();

	let heading = View()
		.class("flex-row items-center gap-2")
		.child(Text(label.clone()).class(classes(&[
			"flex-1",
			Step::Sm.class(),
			Weight::Semibold.class(),
			Tone::Ink.class(),
		])))
		.child(
			Text(dial.value_text())
				.class(classes(&[
					Step::Lg.class(),
					Weight::Bold.class(),
					"tabular-nums",
					Tone::Ink.class(),
				]))
				.test_id(format!("{id}-value")),
		);

	let status_line = Text(status.text())
		.class(classes(&[
			Step::Xs.class(),
			if status.is_beyond() {
				Tone::Ink.class()
			} else {
				Tone::Ink3.class()
			},
			if status.is_beyond() {
				Weight::Semibold.class()
			} else {
				Weight::Normal.class()
			},
		]))
		.aria_live(leptoskit::native::Live::Polite)
		.test_id(format!("{id}-status"));

	let ruler = actions.as_ref().and_then(|actions| actions.ruler.as_ref());
	let ruler_message = ruler.map(Ruler::message);

	let at = actions
		.as_ref()
		.and_then(|actions| actions.verdict)
		.unwrap_or(Verdict::CantTell);
	let reported_tick = View()
		.class("absolute top-0 left-0 w-full h-11")
		.child(ruler_ink(&dial, ruler));
	let thumb = View()
		.class(format!(
			"absolute top-[3px] -ml-[9px] left-[{:.2}%]",
			dial.thumb() * 100.0
		))
		.test_id(format!("{id}-thumb"))
		.child(bob::bob(
			at,
			22,
			Some(bob::Lean::from_utilisation(0.0)),
			dial.is_moved(),
		));

	// A transparent layer of 44 px tall pressables over the bars and the thumb, so the thumb
	// never blocks a tap and no segment is shorter than a touch target.
	let hits = (0..SEGMENTS).map(|index| {
		let actions = actions.clone();
		let target = dial.segment_value(index);
		Pressable(format!("Set {label} to {}", spec.format(target)))
			.class("flex-1 h-11")
			.tab_index(-1)
			.test_id(format!("{id}-seg-{index}"))
			.on_press(move || {
				update(state, |dial| dial.tap_segment(index), actions.as_ref());
			})
	});

	let track = View()
		.class("relative flex-1 h-11")
		.role(Role::Slider)
		.aria_label(label.clone())
		.aria_value_min(spec.display(spec.min))
		.aria_value_max(spec.display(spec.max))
		.aria_value_now(spec.display(dial.value()))
		.aria_value_text(dial.value_text())
		.aria_orientation(leptoskit::native::Orientation::Horizontal)
		.tab_index(0)
		.test_id(format!("{id}-track"))
		.on_key({
			let actions = actions.clone();
			move |key| {
				let Some(steps) = key_steps(&key.key) else {
					return EventOutcome::Unhandled;
				};
				update(state, |dial| dial.nudge(steps), actions.as_ref());
				EventOutcome::Handled
			}
		})
		.child(reported_tick)
		.child(thumb)
		.child(View().class("absolute inset-0 flex-row").children(hits));

	let row = View()
		.class("flex-row items-center gap-2 mt-1")
		.child(stepper(
			Glyph::Minus,
			format!("Decrease {label}"),
			format!("{id}-minus"),
			{
				let actions = actions.clone();
				move || update(state, |dial| dial.nudge(-1), actions.as_ref())
			},
		))
		.child(track)
		.child(stepper(
			Glyph::Plus,
			format!("Increase {label}"),
			format!("{id}-plus"),
			{
				let actions = actions.clone();
				move || update(state, |dial| dial.nudge(1), actions.as_ref())
			},
		));

	let mut presets =
		View()
			.class("flex-row flex-wrap gap-x-2")
			.children(dial.presets().into_iter().map(|preset| {
				let kind = preset.kind;
				let actions = actions.clone();
				let slug = match kind {
					PresetKind::Reported => "reported",
					PresetKind::Limit => "limit",
					PresetKind::Flip => "flip",
				};
				let name = match kind {
					PresetKind::Reported => "Reported",
					PresetKind::Limit => {
						if actions.is_none() && preset.value < spec.reported {
							"Lowest measured"
						} else {
							"Measured edge"
						}
					}
					PresetKind::Flip => {
						if preset.label.starts_with("Holds") {
							"First hold"
						} else {
							"First break"
						}
					}
				};
				let busy = actions
					.as_ref()
					.is_some_and(|actions| actions.finding == Some(kind));
				let value = match (&actions, kind) {
					(Some(actions), PresetKind::Limit) => actions.limit.clone(),
					_ => dial.preset_text(preset.value),
				};
				preset_button(
					&preset.label,
					name,
					Some(value),
					preset.active,
					busy,
					move || {
						if let Some(actions) = &actions {
							(actions.preset)(kind);
						} else {
							update(state, |dial| dial.apply(kind), None);
						}
					},
				)
				.test_id(format!("{id}-preset-{slug}"))
			}));

	if let Some(actions) = actions {
		let label = actions.flip_label;
		let busy = actions.finding == Some(PresetKind::Flip);
		presets = presets.child(
			preset_button(
				label,
				if label == "Holds here" {
					"First hold"
				} else {
					"First break"
				},
				Some(actions.flip),
				false,
				busy,
				move || (actions.preset)(PresetKind::Flip),
			)
			.test_id(format!("{id}-preset-flip")),
		);
	}

	View()
		.class("px-4 pt-3 pb-2")
		.test_id(id)
		.child(heading)
		.child(status_line)
		.child(row)
		.children(
			ruler_message.map(|message| {
				Text(message).class(classes(&[Step::Xs.class(), Tone::Ink2.class()]))
			}),
		)
		.child(presets)
}

#[cfg(test)]
mod tests {
	use leptoskit::native::Role;
	use leptoskit_testing::Finder;
	use leptoskit_testing::Queries;
	use leptoskit_testing::WidgetTester;
	use plumb_engine::InputSpec;
	use plumb_engine::Verdict;
	use plumb_engine::unit::Unit;

	use super::super::dial_state::Flip;
	use super::*;

	fn thrust_dial() -> RwSignal<DialState> {
		let mut input = InputSpec::quantity(
			"thrust",
			"Thrust per engine",
			Unit::MegaNewton,
			(1.0e6, 3.0e6),
			(1.8e6, 2.3e6, 2.6e6),
		);
		input.reported = Some(2.3e6);
		let spec = DialState::from_input(&input)
			.expect("a finite range")
			.spec()
			.clone()
			.with_flip(Some(Flip {
				value: 1.4e6,
				outcome: Verdict::Breaks,
			}));
		RwSignal::new(DialState::new(spec))
	}

	fn mounted(state: RwSignal<DialState>) -> WidgetTester {
		WidgetTester::new(move || Dial(state, "thrust".into()), 390.0, 844.0)
			.expect("the dial lays out")
	}

	fn value(tester: &WidgetTester) -> String {
		tester
			.find(&Finder::test_id("thrust-value"))
			.expect("the value is shown")
			.props
			.text
			.expect("the value is text")
	}

	#[test]
	fn the_dial_shows_name_value_status_and_presets() {
		let _owner = crate::ui::testing::owner();
		let tester = mounted(thrust_dial());
		tester.get_by_text("Thrust per engine").expect("name");
		assert_eq!(value(&tester), "2.30 MN");
		tester.get_by_text("As reported").expect("status line");
		for preset in ["Reported", "Limit", "Breaks here"] {
			tester
				.get_by_role(Role::Button, preset)
				.unwrap_or_else(|error| panic!("{preset}: {error}"));
		}
	}

	#[test]
	fn tapping_a_segment_sets_the_expected_value() {
		let _owner = crate::ui::testing::owner();
		let state = thrust_dial();
		let mut tester = mounted(state);
		tester
			.tap(&Finder::test_id("thrust-seg-0"))
			.expect("segment 0 is tappable");
		assert!(
			(state.get().value() - 1.05e6).abs() < 1.0,
			"{}",
			state.get().value()
		);
		tester.pump();
		assert_eq!(value(&tester), "1.05 MN");
		tester
			.tap(&Finder::test_id("thrust-seg-23"))
			.expect("segment 23 is tappable");
		tester.pump();
		assert_eq!(value(&tester), "2.95 MN");
	}

	#[test]
	fn a_segment_names_the_value_it_sets() {
		let _owner = crate::ui::testing::owner();
		let tester = mounted(thrust_dial());
		tester
			.get_by_label("Set Thrust per engine to 1.05 MN")
			.expect("segment 0 says what it does");
		tester
			.get_by_label("Set Thrust per engine to 2.95 MN")
			.expect("segment 23 says what it does");
	}

	#[test]
	fn the_steppers_move_the_value_and_clamp_at_the_ends() {
		let _owner = crate::ui::testing::owner();
		let state = thrust_dial();
		let mut tester = mounted(state);
		tester
			.tap(&Finder::aria_role(
				Role::Button,
				"Increase Thrust per engine",
			))
			.expect("plus");
		tester.pump();
		assert_eq!(value(&tester), "2.35 MN");
		tester
			.tap(&Finder::aria_role(
				Role::Button,
				"Decrease Thrust per engine",
			))
			.expect("minus");
		tester
			.tap(&Finder::aria_role(
				Role::Button,
				"Decrease Thrust per engine",
			))
			.expect("minus");
		tester.pump();
		assert_eq!(value(&tester), "2.25 MN");
		for _ in 0..60 {
			tester
				.tap(&Finder::test_id("thrust-plus"))
				.expect("plus keeps working at the end");
		}
		tester.pump();
		assert_eq!(
			value(&tester),
			"3.00 MN",
			"the stepper stops at the maximum"
		);
		for _ in 0..60 {
			tester.tap(&Finder::test_id("thrust-minus")).expect("minus");
		}
		tester.pump();
		assert_eq!(
			value(&tester),
			"1.00 MN",
			"the stepper stops at the minimum"
		);
	}

	#[test]
	fn the_presets_set_reported_limit_and_the_flip_point() {
		let _owner = crate::ui::testing::owner();
		let state = thrust_dial();
		let mut tester = mounted(state);
		tester
			.tap(&Finder::test_id("thrust-preset-flip"))
			.expect("Breaks here");
		tester.pump();
		assert_eq!(value(&tester), "1.40 MN");
		// 1.4 MN is below the plausible range, so the status line says so.
		tester
			.get_by_text("Beyond the measured range")
			.expect("status past the edge");
		tester
			.tap(&Finder::test_id("thrust-preset-limit"))
			.expect("Limit");
		tester.pump();
		// The flip point is below, so the limit is the low edge of the possible zone.
		assert_eq!(value(&tester), "1.80 MN");
		tester
			.get_by_text("−0.50 MN from reported")
			.expect("status after a move");
		tester
			.tap(&Finder::test_id("thrust-preset-reported"))
			.expect("Reported");
		tester.pump();
		assert_eq!(value(&tester), "2.30 MN");
		tester.get_by_text("As reported").expect("back to reported");
	}

	#[test]
	fn beyond_the_possible_zone_the_status_says_so_in_words() {
		let _owner = crate::ui::testing::owner();
		let state = thrust_dial();
		let mut tester = mounted(state);
		tester
			.tap(&Finder::test_id("thrust-seg-1"))
			.expect("a beyond segment");
		tester.pump();
		tester
			.get_by_text("Beyond the measured range")
			.expect("the colour is never the only signal");
	}

	#[test]
	fn the_track_is_a_slider_that_reports_its_value_and_takes_arrow_keys() {
		let _owner = crate::ui::testing::owner();
		let state = thrust_dial();
		let mut tester = mounted(state);
		let semantics = tester.semantics();
		assert!(semantics.contains("slider"), "{semantics}");
		tester
			.press_key(
				&Finder::test_id("thrust-track"),
				leptoskit::native::KeyPress::new("ArrowRight"),
			)
			.expect("the track takes keys");
		tester.pump();
		assert_eq!(value(&tester), "2.35 MN");
		tester
			.press_key(
				&Finder::test_id("thrust-track"),
				leptoskit::native::KeyPress::new("ArrowLeft"),
			)
			.expect("the track takes keys");
		tester.pump();
		assert_eq!(value(&tester), "2.30 MN");
		assert_eq!(key_steps("Tab"), None);
	}

	#[test]
	fn every_control_is_a_44_pixel_touch_target() {
		let _owner = crate::ui::testing::owner();
		let tester = mounted(thrust_dial());
		for id in [
			"thrust-minus",
			"thrust-plus",
			"thrust-seg-0",
			"thrust-seg-12",
			"thrust-seg-23",
		] {
			let control = tester.find(&Finder::test_id(id)).expect(id);
			assert!(control.frame.height >= 44.0, "{id}: {:?}", control.frame);
		}
		for id in ["thrust-minus", "thrust-plus"] {
			let control = tester.find(&Finder::test_id(id)).expect(id);
			assert!(control.frame.width >= 44.0, "{id}: {:?}", control.frame);
		}
		let reported = tester
			.get_by_role(Role::Button, "Reported")
			.expect("preset");
		assert!(reported.frame.height >= 44.0);
	}

	#[test]
	fn the_ruler_marks_checked_settings_and_describes_unchecked_ones() {
		let _owner = crate::ui::testing::owner();
		let state = thrust_dial();
		let tester = WidgetTester::new(
			move || {
				LiveDial(
					state,
					"thrust".into(),
					DialActions {
						changed: Arc::new(|| {}),
						preset: Arc::new(|_| {}),
						flip_label: "First break",
						finding: None,
						limit: "Compute value".into(),
						flip: "Compute value".into(),
						ruler: Some(Ruler {
							samples: vec![Sample {
								value: 2_300_000.0,
								verdict: Some(Verdict::Holds),
							}],
							pending: true,
							unavailable: false,
						}),
						verdict: Some(Verdict::Holds),
					},
				)
			},
			390.0,
			400.0,
		)
		.unwrap();
		assert!(
			tester
				.get_by_text("Checking verdicts… Unmarked settings have not been checked.")
				.is_ok()
		);
		assert!(tester.find(&Finder::test_id("thrust-track")).is_ok());
	}

	#[test]
	fn the_thumb_follows_the_value() {
		let _owner = crate::ui::testing::owner();
		let state = thrust_dial();
		let mut tester = mounted(state);
		let before = tester
			.find(&Finder::test_id("thrust-thumb"))
			.expect("thumb")
			.frame
			.x;
		tester
			.tap(&Finder::test_id("thrust-seg-0"))
			.expect("segment 0");
		tester.pump();
		let after = tester
			.find(&Finder::test_id("thrust-thumb"))
			.expect("thumb")
			.frame
			.x;
		assert!(after < before - 100.0, "{before} -> {after}");
	}
}
