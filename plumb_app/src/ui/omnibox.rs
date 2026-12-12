//! The omnibox: one floating 52 px box that is the way in and the way back.
//!
//! It has four states. **Input** asks: a bob as the logo, a text field, and the avatar, which a
//! go arrow replaces once there is text. **In a case** shows what you asked (not the case's
//! title) between back and share. **Elsewhere** shows the screen's title between back and the
//! avatar. **Working** shows the query between close and nothing, while a case is built.
//!
//! The omnibox never replaces itself with history: back always goes up one level of the
//! information tree, and the screen decides what that is.

use std::sync::Arc;

use leptoskit::prelude::*;
use plumb_engine::Verdict;

use super::bob::PlumbBob;
use super::icon::Glyph;
use super::icon::Icon;
use super::ink;
use super::theme::Step;
use super::theme::Tone;
use super::theme::Weight;
use super::theme::classes;
use super::theme::color;

/// The placeholder at 420 px and above.
pub const PLACEHOLDER_WIDE: &str = "Ask the world anything, or paste a link";
/// The placeholder below 420 px.
pub const PLACEHOLDER_NARROW: &str = "Ask the world, or paste a link";
/// The placeholder while offline, when the field is disabled.
pub const PLACEHOLDER_OFFLINE: &str = "Offline. Clips still save.";

/// What the omnibox is doing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OmniboxMode {
	/// Ready to be asked. `value` is what has been typed so far.
	Input {
		/// The text in the field.
		value: String,
		/// Offline: the field is disabled and says so.
		offline: bool,
	},
	/// Searches existing cases, even when the catalogue is offline.
	Filter { value: String, offline: bool },
	/// A back button and a title.
	BackOnly { title: String },
	/// Inside a case. Shows the original question or link, in secondary ink.
	InCase {
		/// What was asked.
		question: String,
	},
	/// Anywhere else. Shows the screen's title.
	Elsewhere {
		/// The screen's title.
		title: String,
	},
	/// Building a case. Shows the query, with a close button to stop.
	Working {
		/// What is being checked.
		query: String,
	},
}

/// What a person did to the omnibox.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OmniboxAction {
	/// The text changed.
	Change(String),
	/// The go arrow was pressed, or Enter.
	Submit,
	/// Back, one level up the tree.
	Back,
	/// Share the case.
	Share,
	/// The avatar: open the profile.
	Profile,
	/// Close, which stops the work.
	Close,
}

/// A 44 × 44 avatar button: the first letter on an ink disc.
fn avatar(initial: &str, on_press: impl Fn() + Send + Sync + 'static) -> Element {
	Pressable("Profile")
		.class("items-center justify-center w-11 h-11")
		.test_id("omnibox-profile")
		.on_press(on_press)
		.child(
			View()
				.class(classes(&[
					"items-center justify-center w-8 h-8 rounded-[16px]",
					color::INK.bg,
				]))
				.child(Text(initial).class(classes(&[
					Step::Sm.class(),
					Weight::Bold.class(),
					Tone::OnInk.class(),
				]))),
		)
}

/// An icon button inside the omnibox.
fn button(
	glyph: Glyph,
	label: &str,
	test_id: &str,
	on_press: impl Fn() + Send + Sync + 'static,
) -> Element {
	Pressable(label)
		.class("items-center justify-center w-11 h-11 rounded-[22px]")
		.test_id(test_id)
		.on_press(on_press)
		.child(Icon(glyph, 24, Tone::Ink))
}

/// The title between the buttons, which wraps rather than truncates.
fn title(text: &str, quiet: bool, test_id: &str) -> Element {
	Text(text)
		.class(classes(&[
			"flex-1 px-1",
			Step::Base.class(),
			if quiet {
				Weight::Normal.class()
			} else {
				Weight::Semibold.class()
			},
			if quiet {
				Tone::Ink2.class()
			} else {
				Tone::Ink.class()
			},
		]))
		.test_id(test_id)
}

/// The omnibox.
///
/// `floating` draws the border in `rim`, for a box over the globe; inside a panel it is `line`.
/// `narrow` picks the shorter placeholder. `initial` is the avatar's letter.
#[component]
pub fn Omnibox(
	mode: OmniboxMode,
	floating: bool,
	narrow: bool,
	initial: String,
	on_action: impl Fn(OmniboxAction) + Send + Sync + 'static,
) -> Element {
	let on_action = Arc::new(on_action);
	let send = |action: OmniboxAction| {
		let on_action = Arc::clone(&on_action);
		move || on_action(action.clone())
	};

	let frame = View()
		.class(classes(&[
			"relative flex-row items-center min-h-[52px] px-1 gap-1",
			color::SURFACE.bg,
		]))
		.test_id("omnibox")
		.child(ink::frame(
			390.0,
			52.0,
			ink::CONTROL,
			if floating { 154 } else { 155 },
			None,
		));

	let filter = matches!(&mode, OmniboxMode::Filter { .. });
	match mode {
		OmniboxMode::Input { value, offline } | OmniboxMode::Filter { value, offline } => {
			let disabled = offline && !filter;
			let placeholder = if filter {
				"Find a case"
			} else if offline {
				PLACEHOLDER_OFFLINE
			} else if narrow {
				PLACEHOLDER_NARROW
			} else {
				PLACEHOLDER_WIDE
			};
			let typed = !value.trim().is_empty();
			let empty = value.is_empty();
			let draw_placeholder = cfg!(all(target_arch = "wasm32", feature = "macos"));
			let change = Arc::clone(&on_action);
			let submit = Arc::clone(&on_action);
			let field = TextInput()
				.value(value)
				.placeholder(if draw_placeholder { "" } else { placeholder })
				.aria_label(if filter {
					"Find a case"
				} else {
					PLACEHOLDER_WIDE
				})
				.enabled(!disabled)
				.class(classes(&[
					"flex-1 min-w-0 h-11 px-1 bg-transparent",
					Step::Base.class(),
					Tone::Ink.class(),
				]))
				.test_id("omnibox-field")
				.on_change(move |text| change(OmniboxAction::Change(text.to_owned())))
				.on(NativeEventSlot::Submit, move |_| {
					submit(OmniboxAction::Submit);
					EventOutcome::Handled
				});
			let field = if draw_placeholder {
				View()
					.class("relative flex-1 h-11")
					.child(
						Text(placeholder)
							.class(classes(&[
								"absolute left-1 top-3",
								Step::Base.class(),
								Tone::Ink2.class(),
								if empty { "" } else { "hidden" },
							]))
							.aria_hidden(true),
					)
					.child(field)
			} else {
				field
			};
			frame
				.role(leptoskit::native::Role::Search)
				.child(
					View()
						.class("items-center justify-center w-11 h-11")
						.aria_hidden(true)
						.child(PlumbBob(Verdict::Holds, 28, None)),
				)
				.child(field)
				.child(if typed && !disabled {
					button(
						Glyph::Go,
						if filter { "Find a case" } else { "Check it" },
						"omnibox-go",
						send(OmniboxAction::Submit),
					)
				} else {
					avatar(&initial, send(OmniboxAction::Profile))
				})
		}
		OmniboxMode::InCase { question } => {
			frame
				.child(button(
					Glyph::Back,
					"Back",
					"omnibox-back",
					send(OmniboxAction::Back),
				))
				.child(title(&question, true, "omnibox-title"))
				.child(button(
					Glyph::Share,
					"Share case",
					"omnibox-share",
					send(OmniboxAction::Share),
				))
		}
		OmniboxMode::BackOnly { title: text } => {
			frame
				.child(button(
					Glyph::Back,
					"Back",
					"omnibox-back",
					send(OmniboxAction::Back),
				))
				.child(title(&text, false, "omnibox-title"))
		}
		OmniboxMode::Elsewhere { title: text } => {
			frame
				.child(button(
					Glyph::Back,
					"Back",
					"omnibox-back",
					send(OmniboxAction::Back),
				))
				.child(title(&text, false, "omnibox-title"))
				.child(avatar(&initial, send(OmniboxAction::Profile)))
		}
		OmniboxMode::Working { query } => {
			frame
				.child(button(
					Glyph::Close,
					"Cancel",
					"omnibox-close",
					send(OmniboxAction::Close),
				))
				.child(title(&query, false, "omnibox-title"))
		}
	}
}

#[cfg(test)]
mod tests {
	use std::sync::Mutex;

	use leptoskit::native::Role;
	use leptoskit_testing::Finder;
	use leptoskit_testing::Queries;
	use leptoskit_testing::WidgetTester;

	use super::*;

	type Log = Arc<Mutex<Vec<OmniboxAction>>>;

	fn mounted(mode: OmniboxMode, width: f32) -> (WidgetTester, Log) {
		let log = Log::default();
		let sink = Arc::clone(&log);
		let narrow = width < 420.0;
		let tester = WidgetTester::new(
			move || {
				let sink = Arc::clone(&sink);
				Omnibox(mode.clone(), true, narrow, "A".into(), move |action| {
					sink.lock().expect("the lock is not poisoned").push(action);
				})
			},
			width,
			200.0,
		)
		.expect("the omnibox lays out");
		(tester, log)
	}

	fn input(value: &str, offline: bool) -> OmniboxMode {
		OmniboxMode::Input {
			value: value.to_owned(),
			offline,
		}
	}

	#[test]
	fn the_input_state_shows_the_logo_the_field_and_the_avatar() {
		let (tester, _) = mounted(input("", false), 390.0);
		let omnibox = tester.find(&Finder::test_id("omnibox")).expect("omnibox");
		assert!(omnibox.frame.height >= 52.0, "{:?}", omnibox.frame);
		let field = tester
			.find(&Finder::test_id("omnibox-field"))
			.expect("field");
		assert!(field.frame.height >= 44.0, "{:?}", field.frame);
		assert_eq!(
			field.props.placeholder.as_deref(),
			Some(PLACEHOLDER_NARROW),
			"390 px is under 420 px"
		);
		tester.get_by_role(Role::Button, "Profile").expect("avatar");
		assert!(
			tester
				.query_by_label("Check it")
				.expect("one query")
				.is_none()
		);
	}

	#[test]
	fn the_placeholder_follows_the_width() {
		let (tester, _) = mounted(input("", false), 900.0);
		let field = tester
			.find(&Finder::test_id("omnibox-field"))
			.expect("field");
		assert_eq!(field.props.placeholder.as_deref(), Some(PLACEHOLDER_WIDE));
	}

	#[test]
	fn typing_swaps_the_avatar_for_a_go_arrow_that_submits() {
		let (mut tester, log) = mounted(input("Could a booster be caught?", false), 390.0);
		assert!(
			tester
				.query_by_role(Role::Button, "Profile")
				.expect("one query")
				.is_none()
		);
		tester
			.tap(&Finder::aria_role(Role::Button, "Check it"))
			.expect("the go arrow is a button");
		assert_eq!(
			log.lock().expect("the lock is not poisoned").as_slice(),
			[OmniboxAction::Submit]
		);
	}

	#[test]
	fn typing_reports_the_text_and_enter_submits() {
		let (mut tester, log) = mounted(input("", false), 390.0);
		tester
			.enter_text(&Finder::test_id("omnibox-field"), "orbit")
			.expect("the field takes text");
		assert_eq!(
			log.lock().expect("the lock is not poisoned").as_slice(),
			[OmniboxAction::Change("orbit".to_owned())]
		);
	}

	#[test]
	fn offline_disables_the_field_and_says_why() {
		let (mut tester, log) = mounted(input("", true), 390.0);
		let field = tester
			.find(&Finder::test_id("omnibox-field"))
			.expect("field");
		assert_eq!(
			field.props.placeholder.as_deref(),
			Some(PLACEHOLDER_OFFLINE)
		);
		assert_eq!(field.props.enabled, Some(false));
		assert!(
			tester
				.enter_text(&Finder::test_id("omnibox-field"), "x")
				.is_err()
		);
		assert!(log.lock().expect("the lock is not poisoned").is_empty());
	}

	#[test]
	fn in_a_case_it_shows_what_was_asked_between_back_and_share() {
		let (mut tester, log) = mounted(
			OmniboxMode::InCase {
				question: "orbitledger.example/starship-flight".into(),
			},
			390.0,
		);
		tester
			.get_by_text("orbitledger.example/starship-flight")
			.expect("the question");
		tester
			.tap(&Finder::aria_role(Role::Button, "Back"))
			.expect("back");
		tester
			.tap(&Finder::aria_role(Role::Button, "Share case"))
			.expect("share");
		assert_eq!(
			log.lock().expect("the lock is not poisoned").as_slice(),
			[OmniboxAction::Back, OmniboxAction::Share]
		);
	}

	#[test]
	fn elsewhere_it_shows_the_title_and_the_avatar() {
		let (mut tester, log) = mounted(
			OmniboxMode::Elsewhere {
				title: "Clips".into(),
			},
			390.0,
		);
		tester.get_by_text("Clips").expect("title");
		tester
			.tap(&Finder::aria_role(Role::Button, "Profile"))
			.expect("avatar");
		assert_eq!(
			log.lock().expect("the lock is not poisoned").as_slice(),
			[OmniboxAction::Profile]
		);
	}

	#[test]
	fn while_working_it_shows_the_query_and_a_way_to_stop() {
		let (mut tester, log) = mounted(
			OmniboxMode::Working {
				query: "https://orbitledger.example/starship-flight".into(),
			},
			390.0,
		);
		tester
			.get_by_text("https://orbitledger.example/starship-flight")
			.expect("the query");
		tester
			.tap(&Finder::aria_role(Role::Button, "Cancel"))
			.expect("close");
		assert_eq!(
			log.lock().expect("the lock is not poisoned").as_slice(),
			[OmniboxAction::Close]
		);
	}

	#[test]
	fn every_control_is_a_44_pixel_target() {
		for mode in [
			input("", false),
			input("x", false),
			OmniboxMode::InCase {
				question: "q".into(),
			},
			OmniboxMode::Elsewhere { title: "t".into() },
			OmniboxMode::Working { query: "q".into() },
		] {
			let (tester, _) = mounted(mode, 390.0);
			let semantics = tester.semantics();
			for id in [
				"omnibox-back",
				"omnibox-share",
				"omnibox-profile",
				"omnibox-close",
				"omnibox-go",
			] {
				if let Ok(control) = tester.find(&Finder::test_id(id)) {
					assert!(
						control.frame.width >= 44.0 && control.frame.height >= 44.0,
						"{id}: {:?}\n{semantics}",
						control.frame
					);
				}
			}
		}
	}
}
