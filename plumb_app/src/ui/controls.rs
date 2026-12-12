//! Buttons, pills, dividers and skeleton bars.
//!
//! Every control is a `Pressable` (the generated native apps have no switch, slider or checkbox)
//! with its label as the accessible name, and every control is at least 44 × 44 logical pixels.
//! Pills look 36 px tall inside a 44 px pressable, so the target is the size and the pill is the
//! shape.

use std::sync::Arc;

use leptoskit::native::Role;
use leptoskit::prelude::*;

use super::icon::Glyph;
use super::icon::Icon;
use super::theme::Radius;
use super::theme::Step;
use super::theme::Timing;
use super::theme::Tone;
use super::theme::classes;
use super::theme::color;

/// Which button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonKind {
	/// The main action: an amber fill. One per surface.
	Primary,
	/// Any other action: a surface fill and an `edge` outline.
	Secondary,
	/// A quiet action, outlined in `line` rather than `edge`: Keep for later, Back to reported.
	Quiet,
}

/// A button: 44 px tall at least, 12 px radius, the label in `base`/600.
///
/// Pressing changes the fill. Chain `.class("flex-1")` to share a row, and `.test_id(…)` to find it.
#[component]
pub fn ActionButton(
	label: String,
	kind: ButtonKind,
	enabled: bool,
	on_press: impl Fn() + Send + Sync + 'static,
) -> Element {
	let (fill, edge, text, pressed) = match kind {
		ButtonKind::Primary => {
			(
				color::ACCENT,
				color::ACCENT,
				color::ON_ACCENT,
				color::ACCENT_PRESSED,
			)
		}
		ButtonKind::Secondary => (color::SURFACE, color::EDGE, color::INK, color::SURFACE_2),
		ButtonKind::Quiet => (color::SURFACE, color::LINE, color::INK_2, color::SURFACE_2),
	};
	Pressable(label.clone())
		.class(classes(&[
			"self-start min-h-11 items-center justify-center border rounded-xl px-4 py-2",
			fill.bg,
			edge.border,
			if enabled {
				pressed.active_bg
			} else {
				"opacity-50"
			},
			Timing::Press.class(),
		]))
		.enabled(enabled)
		.on_press(on_press)
		.child(Text(label).class(classes(&[
			Step::Base.class(),
			"font-semibold text-center",
			text.text,
		])))
}

/// A 44 × 44 round button that holds one icon, such as back, close or share.
#[component]
pub fn IconButton(
	glyph: Glyph,
	label: String,
	tone: Tone,
	on_press: impl Fn() + Send + Sync + 'static,
) -> Element {
	Pressable(label)
		.class("items-center justify-center w-11 h-11 rounded-[22px]")
		.on_press(on_press)
		.child(Icon(glyph, 24, tone))
}

/// A pill: 36 px tall inside a 44 px pressable. Selected pills are amber; the rest are surface.
///
/// A pill on its own is a toggle button. Use [`PillGroup`] for a set of which exactly one is on.
#[component]
pub fn Pill(label: String, selected: bool, on_press: impl Fn() + Send + Sync + 'static) -> Element {
	pill_pressable(&label, &label, selected)
		.aria_pressed(selected)
		.on_press(on_press)
}

/// The pressable and the pill inside it, before any role or handler.
fn pill_pressable(name: &str, shown: &str, selected: bool) -> Element {
	let (fill, edge, text) = if selected {
		(color::ACCENT, color::ACCENT, color::ON_ACCENT)
	} else {
		(color::SURFACE, color::LINE, color::INK_2)
	};
	Pressable(name).class("justify-center min-h-11").child(
		View()
			.class(classes(&[
				"flex-row items-center h-9 px-3 rounded-[18px] border",
				fill.bg,
				edge.border,
			]))
			.child(Text(shown).class(classes(&[
				Step::Sm.class(),
				"font-semibold text-center",
				text.text,
			]))),
	)
}

/// One choice in a [`PillGroup`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PillOption {
	/// What the group reports when the pill is chosen.
	pub id: String,
	/// The label.
	pub label: String,
	/// Whether to mark the pill with a •: "this dial has been moved".
	pub marked: bool,
}

impl PillOption {
	/// An unmarked option.
	#[must_use]
	pub fn new(id: &str, label: &str) -> Self {
		Self {
			id: id.to_owned(),
			label: label.to_owned(),
			marked: false,
		}
	}

	/// The same option, marked.
	#[must_use]
	pub fn marked(mut self, marked: bool) -> Self {
		self.marked = marked;
		self
	}
}

/// A row of pills of which exactly one is selected, such as the dial picker.
///
/// `label` names the group for screen readers. Pills wrap onto a second line rather than
/// scrolling, because drag does not work outside scroll views on every platform.
/// `on_select` receives the chosen option's `id`.
#[component]
pub fn PillGroup(
	label: String,
	options: Vec<PillOption>,
	selected: String,
	on_select: impl Fn(&str) + Send + Sync + 'static,
) -> Element {
	let on_select = Arc::new(on_select);
	View()
		.class("flex-row flex-wrap gap-x-2")
		.role(Role::TabList)
		.aria_label(label)
		.children(options.into_iter().map(|option| {
			let chosen = option.id == selected;
			let shown = if option.marked {
				format!("{} •", option.label)
			} else {
				option.label.clone()
			};
			let name = if option.marked {
				format!("{}, changed", option.label)
			} else {
				option.label.clone()
			};
			let id = option.id;
			let on_select = Arc::clone(&on_select);
			pill_pressable(&name, &shown, chosen)
				.role(Role::Tab)
				.aria_selected(chosen)
				.test_id(format!("pill-{id}"))
				.on_press(move || on_select(&id))
		}))
}

/// A 1 px rule in `line`. `inset` indents it from the left, to line up with text.
#[component]
pub fn Divider(inset: u32) -> Element {
	View()
		.class(format!("ml-[{inset}px] h-3 justify-center"))
		.aria_hidden(true)
		.child(View().class(classes(&["h-[1px]", color::LINE.bg])))
}

/// A placeholder bar for content that is loading: `surface-2`, rounded, `width_percent` of its
/// row wide and `height` tall.
#[component]
pub fn Skeleton(width_percent: u32, height: u32) -> Element {
	View()
		.class(classes(&[
			&format!("w-[{width_percent}%] h-[{height}px]"),
			Radius::Xl.class(),
			color::SURFACE_2.bg,
		]))
		.aria_hidden(true)
}

#[cfg(test)]
mod tests {
	use std::sync::atomic::AtomicUsize;
	use std::sync::atomic::Ordering;

	use leptoskit_testing::Finder;
	use leptoskit_testing::Queries;
	use leptoskit_testing::WidgetTester;

	use super::*;

	fn tester(render: impl FnMut() -> Element + 'static) -> WidgetTester {
		WidgetTester::new(render, 390.0, 844.0).expect("the screen lays out")
	}

	#[test]
	fn a_button_presses_and_is_at_least_44_pixels_tall() {
		let presses = Arc::new(AtomicUsize::new(0));
		let counter = Arc::clone(&presses);
		let mut tester = tester(move || {
			let counter = Arc::clone(&counter);
			ActionButton("Save".into(), ButtonKind::Primary, true, move || {
				counter.fetch_add(1, Ordering::SeqCst);
			})
		});
		let button = tester
			.get_by_role(Role::Button, "Save")
			.expect("the button is named by its label");
		assert!(button.frame.height >= 44.0, "{:?}", button.frame);
		tester
			.tap(&Finder::aria_role(Role::Button, "Save"))
			.expect("tapping presses");
		assert_eq!(presses.load(Ordering::SeqCst), 1);
	}

	#[test]
	fn a_disabled_button_does_not_press() {
		let presses = Arc::new(AtomicUsize::new(0));
		let counter = Arc::clone(&presses);
		let mut tester = tester(move || {
			let counter = Arc::clone(&counter);
			ActionButton(
				"Check 0 claims".into(),
				ButtonKind::Secondary,
				false,
				move || {
					counter.fetch_add(1, Ordering::SeqCst);
				},
			)
		});
		assert!(
			tester
				.tap(&Finder::aria_role(Role::Button, "Check 0 claims"))
				.is_err(),
			"a disabled control rejects a tap"
		);
		assert_eq!(presses.load(Ordering::SeqCst), 0);
	}

	#[test]
	fn every_button_kind_builds() {
		for kind in [
			ButtonKind::Primary,
			ButtonKind::Secondary,
			ButtonKind::Quiet,
		] {
			drop(ActionButton("Go".into(), kind, true, || {}));
		}
	}

	#[test]
	fn a_pill_is_a_44_pixel_target_around_a_36_pixel_shape() {
		let tester = tester(|| Pill("Reported".into(), false, || {}));
		let target = tester
			.get_by_role(Role::Button, "Reported")
			.expect("the pill is a named button");
		assert!(target.frame.height >= 44.0, "{:?}", target.frame);
		let label = tester.get_by_text("Reported").expect("the label is text");
		assert!(label.frame.height < 36.0);
	}

	#[test]
	fn a_pill_group_selects_one_option_at_a_time() {
		let chosen = Arc::new(std::sync::Mutex::new(String::from("wind")));
		let state = Arc::clone(&chosen);
		let mut tester = tester(move || {
			let write = Arc::clone(&state);
			let read = state.lock().expect("the lock is not poisoned").clone();
			PillGroup(
				"Dials".into(),
				vec![
					PillOption::new("wind", "Wind"),
					PillOption::new("fuel", "Propellant").marked(true),
					PillOption::new("engines", "Engines"),
				],
				read,
				move |id| *write.lock().expect("the lock is not poisoned") = id.to_owned(),
			)
		});
		let selected = |tester: &WidgetTester, name: &str| {
			tester
				.semantics()
				.lines()
				.any(|line| line.contains(name) && line.contains("selected=true"))
		};
		assert!(selected(&tester, "Wind"), "{}", tester.semantics());
		// A marked pill is named with what the bullet means.
		tester
			.tap(&Finder::aria_role(Role::Tab, "Propellant, changed"))
			.expect("the marked pill is a tab named for its change");
		tester.pump();
		assert_eq!(
			chosen.lock().expect("the lock is not poisoned").as_str(),
			"fuel"
		);
		assert!(selected(&tester, "Propellant"), "{}", tester.semantics());
		assert!(!selected(&tester, "Wind"));
		assert!(tester.semantics().contains("tablist"));
	}

	#[test]
	fn dividers_and_skeletons_keep_their_insets_and_sizes() {
		let tester = tester(|| {
			View()
				.child(Divider(56).test_id("rule"))
				.child(Skeleton(60, 24).test_id("bar"))
		});
		let rule = tester.find(&Finder::test_id("rule")).expect("rule");
		assert!((rule.frame.height - 12.0).abs() < 0.01 && (rule.frame.x - 56.0).abs() < 0.01);
		let bar = tester.find(&Finder::test_id("bar")).expect("bar");
		assert!((bar.frame.height - 24.0).abs() < 0.01);
		assert!((bar.frame.width - 234.0).abs() < 1.0, "{:?}", bar.frame);
	}
}
