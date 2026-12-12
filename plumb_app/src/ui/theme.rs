//! Plumb's design tokens: the paper and night palettes, the type scale, spacing, radii and motion.
//!
//! # How colour works
//!
//! Every colour is a [`Token`]: a pair of hex values, one for paper and one for night, and the
//! Tailwind classes that paint with them (`bg-[#FFFFFF] dark:bg-[#121B27]`). A component never
//! writes a hex value. It asks the token for the property it needs (`color::SURFACE.bg`).
//!
//! LeptosKit compiles those classes the same way everywhere. On the web the `dark:` variant
//! becomes a CSS rule that follows the page's appearance, and on iOS, Android and macOS the host
//! resolves it against the appearance the app chose. So there is exactly one piece of state, the
//! app's [`appearance`](leptoskit::appearance): [`Mode::apply`] sets it, [`Mode::current`] reads
//! it, and no component has to rebuild or re-read anything when it changes.
//!
//! Unless the app already has an explicit choice, [`init`] chooses
//! [`Mode::Night`] before the first screen is built.
//!
//! Vector drawings cannot take a `dark:` class on each path, so they paint with `currentColor`
//! and take their colour from a `text-[...]` token class on the element. See
//! [`bob`](super::bob).

use leptoskit::appearance;
use leptoskit::appearance::Appearance;
use leptoskit::native::animation::Curve;
use leptoskit::native::animation::Easing;

/// One design colour: its paper and night values, and the classes that paint with it.
///
/// Build tokens only with [`tokens!`](crate::ui::theme); each one carries the classes already
/// joined, so using it costs nothing.
#[derive(Clone, Copy, Debug)]
pub struct Token {
	/// The hex value on paper.
	pub paper: &'static str,
	/// The hex value at night.
	pub night: &'static str,
	/// `bg-[…] dark:bg-[…]`.
	pub bg: &'static str,
	/// `text-[…] dark:text-[…]`. Also the colour a `Vector` paints `currentColor` with.
	pub text: &'static str,
	/// `border-[…] dark:border-[…]`.
	pub border: &'static str,
	/// `active:bg-[…] dark:active:bg-[…]`, for a pressed `Button` or `Pressable`.
	pub active_bg: &'static str,
}

impl Token {
	/// The hex value in `mode`.
	#[must_use]
	pub const fn hex(&self, mode: Mode) -> &'static str {
		match mode {
			Mode::Paper => self.paper,
			Mode::Night => self.night,
		}
	}
}

macro_rules! tokens {
	($($(#[$doc:meta])* $name:ident: $paper:literal, $night:literal;)*) => {
		$(
			$(#[$doc])*
			pub const $name: Token = Token {
				paper: $paper,
				night: $night,
				bg: concat!("bg-[", $paper, "] dark:bg-[", $night, "]"),
				text: concat!("text-[", $paper, "] dark:text-[", $night, "]"),
				border: concat!("border-[", $paper, "] dark:border-[", $night, "]"),
				active_bg: concat!("active:bg-[", $paper, "] dark:active:bg-[", $night, "]"),
			};
		)*

		/// Every colour token with its name, in the order the design lists them.
		pub const ALL: &[(&str, Token)] = &[$((stringify!($name), $name)),*];
	};
}

/// The colour tokens, from the design document's tables. Contrast figures are WCAG 2.x against
/// the surface the token sits on.
pub mod color {
	use super::Token;

	tokens! {
		/// Ground where there is no globe. Not the globe's backdrop.
		PAPER: "#F3F6FA", "#0B1018";
		/// Sheets, panels, cards and the omnibox.
		SURFACE: "#FFFFFF", "#121B27";
		/// Insets, skeletons and pressed rows.
		SURFACE_2: "#E7EEF6", "#1B2736";
		/// Dividers and resting borders.
		LINE: "#CFD9E5", "#2C3B4D";
		/// Control outlines: buttons, steppers, checkboxes.
		EDGE: "#71849A", "#657D97";
		/// The border of a surface floating over the globe.
		RIM: "#B8C7D8", "#34465B";
		/// Primary text and dial thumb.
		INK: "#142133", "#EDF3FA";
		/// Secondary text, the bob line, the reported tick.
		INK_2: "#465A70", "#A3B3C6";
		/// Tertiary text, metadata, the true mark.
		INK_3: "#465A70", "#A3B3C6";
		/// Verdict Holds, and "fits".
		HOLDS: "#006478", "#57DBEF";
		/// The Holds chip ground.
		HOLDS_WASH: "#D8F5FA", "#103742";
		/// Verdict Strained.
		STRAINED: "#815000", "#FFB650";
		/// The Strained chip ground.
		STRAINED_WASH: "#FFF0D5", "#402F18";
		/// Verdict Breaks, and "doesn't fit".
		BREAKS: "#A52D33", "#FF8980";
		/// The Breaks chip ground.
		BREAKS_WASH: "#FFE4E2", "#43252D";
		/// Verdict Can't tell.
		UNKNOWN: "#465A70", "#A3B3C6";
		/// The Can't tell chip ground.
		UNKNOWN_WASH: "#E7EEF6", "#1B2736";
		/// The dial's possible zone.
		ZONE_POSSIBLE: "#E7EEF6", "#1B2736";
		/// The dial's beyond-possible zone.
		ZONE_BEYOND: "#CFD9E5", "#34465B";
		SWIPE_INK: "#142133", "#EDF3FA";
		ACCENT: "#FFB650", "#FFB650";
		ON_ACCENT: "#142133", "#0B1018";
		ACCENT_PRESSED: "#F7A12F", "#F7A12F";
		/// Text on an ink button. The design table lists paper only; night is the prototype's.
		ON_INK: "#FFFFFF", "#121B27";
		/// The OS status bar and home bar drawn over the globe, in both themes.
		ON_GLOBE: "#FFFFFF", "#FFFFFF";
		/// A label or close-up fill on the globe layer, in both themes. The gallery also uses it
		/// as the near-black ground that stands in for the globe behind floating surfaces.
		SLATE: "#0B1018", "#0B1018";
	}
}

/// Joins class strings with spaces. Components build their classes from token fields, which are
/// `&'static str`, so this is the only allocation a class costs.
#[must_use]
pub fn classes(parts: &[&str]) -> String {
	parts.join(" ")
}

/// The two palettes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Mode {
	/// Dark ink on a cool light surface.
	Paper,
	/// Light ink on navy. The default.
	#[default]
	Night,
}

impl Mode {
	/// Both modes, in the order a picker lists them.
	pub const ALL: [Self; 2] = [Self::Paper, Self::Night];

	/// The word people see.
	#[must_use]
	pub const fn label(self) -> &'static str {
		match self {
			Self::Paper => "Paper",
			Self::Night => "Night",
		}
	}

	/// The app appearance this mode is.
	#[must_use]
	pub const fn appearance(self) -> Appearance {
		match self {
			Self::Paper => Appearance::Light,
			Self::Night => Appearance::Dark,
		}
	}

	/// The mode an appearance shows. Following the device is not a Plumb choice, so it reads as
	/// night, the default.
	#[must_use]
	pub const fn from_appearance(appearance: Appearance) -> Self {
		match appearance {
			Appearance::Dark | Appearance::System => Self::Night,
			Appearance::Light => Self::Paper,
		}
	}

	/// The mode the app shows now. Reading it in a screen subscribes the screen to the change.
	#[must_use]
	pub fn current() -> Self {
		Self::from_appearance(appearance::get())
	}

	/// Makes this the mode of the whole app. Every `dark:` class follows, with no rebuild.
	pub fn apply(self) {
		appearance::set(self.appearance());
	}
}

/// Chooses [`Mode::Night`] unless the app has already chosen. Call it once before the first
/// screen is built.
pub fn init() {
	if appearance::get_untracked() == Appearance::System {
		Mode::default().apply();
	}
}

/// The type scale. A step is a size and a line height; weight and colour are separate.
///
/// Never set text below 13 px.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
	/// 13 / 16. Metadata, legends, labels.
	Xs,
	/// 14 / 20. Body in sheets, rows, readout sentences.
	Sm,
	/// 16 / 24. Claim titles, inputs, buttons.
	Base,
	/// 18 / 24. Dial values, section titles.
	Lg,
	/// 20 / 28. Case title.
	Xl,
	/// 24 / 32. Readout metric, first-run headline.
	X2l,
	/// 36 / 40. Instrument readouts.
	X4l,
}

impl Step {
	/// The font size in logical pixels.
	#[must_use]
	pub const fn size(self) -> f32 {
		match self {
			Self::Xs => 13.0,
			Self::Sm => 14.0,
			Self::Base => 16.0,
			Self::Lg => 18.0,
			Self::Xl => 20.0,
			Self::X2l => 24.0,
			Self::X4l => 36.0,
		}
	}

	/// The line height in logical pixels.
	#[must_use]
	pub const fn line(self) -> f32 {
		match self {
			Self::Xs => 16.0,
			Self::Sm => 20.0,
			Self::Base | Self::Lg => 24.0,
			Self::Xl => 28.0,
			Self::X2l => 32.0,
			Self::X4l => 40.0,
		}
	}

	/// The size and line height as one class (`text-sm/5`).
	#[must_use]
	pub const fn class(self) -> &'static str {
		match self {
			Self::Xs => "text-[13px] leading-4",
			Self::Sm => "text-sm/5",
			Self::Base => "text-base/6",
			Self::Lg => "text-lg/6",
			Self::Xl => "text-xl/7",
			Self::X2l => "text-2xl/8",
			Self::X4l => "text-4xl/10",
		}
	}
}

/// Font weight. The system font only, with no letter spacing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weight {
	/// 400.
	Normal,
	/// 500.
	Medium,
	/// 600.
	Semibold,
	/// 700.
	Bold,
}

impl Weight {
	/// The Tailwind class.
	#[must_use]
	pub const fn class(self) -> &'static str {
		match self {
			Self::Normal => "font-normal",
			Self::Medium => "font-medium",
			Self::Semibold => "font-semibold",
			Self::Bold => "font-bold",
		}
	}
}

/// The ink a piece of text is set in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
	/// Primary text.
	Ink,
	/// Secondary text.
	Ink2,
	/// Tertiary text and metadata.
	Ink3,
	/// Text on an ink fill.
	OnInk,
	/// The Holds colour.
	Holds,
	/// The Strained colour.
	Strained,
	/// The Breaks colour.
	Breaks,
	/// The Can't tell colour.
	Unknown,
}

impl Tone {
	/// The colour token.
	#[must_use]
	pub const fn token(self) -> Token {
		match self {
			Self::Ink => color::INK,
			Self::Ink2 => color::INK_2,
			Self::Ink3 => color::INK_3,
			Self::OnInk => color::ON_INK,
			Self::Holds => color::HOLDS,
			Self::Strained => color::STRAINED,
			Self::Breaks => color::BREAKS,
			Self::Unknown => color::UNKNOWN,
		}
	}

	/// The `text-[…]` class.
	#[must_use]
	pub const fn class(self) -> &'static str {
		self.token().text
	}
}

/// Spacing on a 4 px grid. The sheet gutter is [`Space::S4`]; floating surfaces sit
/// [`Space::S2`] (phone) or [`Space::S4`] (wide) from the screen edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Space {
	/// 4.
	S1,
	/// 8.
	S2,
	/// 12.
	S3,
	/// 16.
	S4,
	/// 24.
	S6,
	/// 32.
	S8,
	/// 48.
	S12,
}

impl Space {
	/// The size in logical pixels.
	#[must_use]
	pub const fn px(self) -> f32 {
		match self {
			Self::S1 => 4.0,
			Self::S2 => 8.0,
			Self::S3 => 12.0,
			Self::S4 => 16.0,
			Self::S6 => 24.0,
			Self::S8 => 32.0,
			Self::S12 => 48.0,
		}
	}
}

/// The smallest a control may be, in logical pixels, on either axis.
pub const TOUCH_TARGET: f32 = 44.0;

/// Radius, one per box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Radius {
	/// 3 px, track segments.
	Sm,
	/// 8 px, small tags.
	Lg,
	/// 12 px, buttons, insets, steppers.
	Xl,
	/// 16 px, cards and the omnibox.
	X2l,
	/// 24 px, the sheet and the panel, with all four corners rounded, because native has no
	/// per-corner radius.
	X3l,
}

impl Radius {
	/// The radius in logical pixels.
	#[must_use]
	pub const fn px(self) -> f32 {
		match self {
			Self::Sm => 3.0,
			Self::Lg => 8.0,
			Self::Xl => 12.0,
			Self::X2l => 16.0,
			Self::X3l => 24.0,
		}
	}

	/// The class that rounds a box `height` logical pixels tall into a pill or a circle: a
	/// radius of half its height.
	///
	/// This is how pills, chips, avatars and the dial thumb are rounded. The generated native
	/// apps do not draw a box rounded with `rounded-full`, whose radius is far larger than the
	/// box, so a pill always names its real radius.
	#[must_use]
	pub fn pill(height: u32) -> String {
		format!("rounded-[{}px]", f64::from(height) / 2.0)
	}

	/// The Tailwind class.
	#[must_use]
	pub const fn class(self) -> &'static str {
		match self {
			Self::Sm => "rounded-[3px]",
			Self::Lg => "rounded-lg",
			Self::Xl => "rounded-xl",
			Self::X2l => "rounded-2xl",
			Self::X3l => "rounded-3xl",
		}
	}
}

/// How long things take. All motion is declarative: a class changes and the platform animates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Timing {
	/// 120 ms ease-out. The pressed state.
	Press,
	/// 200 ms ease-out. The dial thumb and a chip swap.
	Quick,
	/// 320 ms, `cubic-bezier(.2,.8,.2,1)`. A sheet changing detent.
	Sheet,
	/// 600 ms ease-out. The bob settling into a new lean.
	Settle,
}

impl Timing {
	/// The duration in milliseconds.
	#[must_use]
	pub const fn millis(self) -> u32 {
		match self {
			Self::Press => 120,
			Self::Quick => 200,
			Self::Sheet => 320,
			Self::Settle => 600,
		}
	}

	/// The transition classes.
	#[must_use]
	pub const fn class(self) -> &'static str {
		match self {
			Self::Press => "transition duration-[120ms] ease-out",
			Self::Quick => "transition duration-[200ms] ease-out",
			Self::Sheet => "transition duration-[320ms] ease-[cubic-bezier(.2,.8,.2,1)]",
			Self::Settle => "transition duration-[600ms] ease-out",
		}
	}

	/// The same motion as a curve, for `layout_transition`: native animates a widget that layout
	/// moves, where the web animates the class change above.
	#[must_use]
	pub const fn curve(self) -> Curve {
		let easing = match self {
			Self::Sheet => Easing::CubicBezier([0.2, 0.8, 0.2, 1.0]),
			_ => Easing::EASE_OUT,
		};
		Curve::timing(self.millis() as f32, easing)
	}
}

#[cfg(test)]
mod tests {
	use leptoskit::prelude::*;

	use super::*;

	fn resolved_background(class: &str, dark: bool) -> Color {
		let element = View().class(class).resolved(&StyleContext {
			dark,
			..StyleContext::default()
		});
		element
			.props
			.background
			.expect("the class sets a background")
	}

	#[test]
	fn every_token_is_valid_hex_in_both_modes() {
		let _owner = crate::ui::testing::owner();
		for (name, token) in color::ALL {
			for hex in [token.paper, token.night] {
				assert!(
					hex.len() == 7
						&& hex.starts_with('#')
						&& hex[1..].chars().all(|c| c.is_ascii_hexdigit()),
					"{name}: {hex} is not #rrggbb"
				);
			}
		}
	}

	#[test]
	fn the_design_values_are_exact() {
		let _owner = crate::ui::testing::owner();
		assert_eq!(Mode::default(), Mode::Night);
		assert_eq!(color::PAPER.night, "#0B1018");
		assert_eq!(color::SURFACE_2.night, "#1B2736");
		assert_eq!(color::INK.night, "#EDF3FA");
		assert_eq!(color::INK_2.night, "#A3B3C6");
		assert_eq!(color::ACCENT.night, "#FFB650");
		assert_eq!(color::SURFACE.hex(Mode::Paper), "#FFFFFF");
		assert_eq!(color::SURFACE.hex(Mode::Night), "#121B27");
		assert_eq!(color::BREAKS.paper, "#A52D33");
		assert_eq!(color::BREAKS.night, "#FF8980");
		assert_eq!(color::ZONE_BEYOND.night, "#34465B");
		assert_eq!(color::RIM.night, "#34465B");
	}

	#[test]
	fn a_token_class_follows_the_appearance_on_every_property() {
		let _owner = crate::ui::testing::owner();
		assert_eq!(
			color::SURFACE.bg,
			"bg-[#FFFFFF] dark:bg-[#121B27]",
			"the class joins paper and night"
		);
		assert_eq!(
			resolved_background(color::SURFACE.bg, false),
			Color::hex("#FFFFFF").expect("valid")
		);
		assert_eq!(
			resolved_background(color::SURFACE.bg, true),
			Color::hex("#121B27").expect("valid")
		);
	}

	#[test]
	fn token_borders_text_and_pressed_states_compile() {
		let _owner = crate::ui::testing::owner();
		for (_, token) in color::ALL {
			// A class the compiler rejects panics here, as it would on a real screen.
			drop(View().class(format!("border {} {}", token.border, token.text)));
			// A pressed style is only valid on a control that can be pressed.
			drop(Pressable("Press").class(token.active_bg));
		}
	}

	#[test]
	fn type_steps_compile_and_match_the_scale() {
		let _owner = crate::ui::testing::owner();
		let steps = [
			(Step::Xs, 13.0, 16.0),
			(Step::Sm, 14.0, 20.0),
			(Step::Base, 16.0, 24.0),
			(Step::Lg, 18.0, 24.0),
			(Step::Xl, 20.0, 28.0),
			(Step::X2l, 24.0, 32.0),
			(Step::X4l, 36.0, 40.0),
		];
		for (step, size, line) in steps {
			assert!((step.size() - size).abs() < f32::EPSILON);
			assert!((step.line() - line).abs() < f32::EPSILON);
			let text = Text("Plumb").class(classes(&[step.class(), Weight::Bold.class()]));
			let resolved = text.resolved(&StyleContext::default());
			assert_eq!(resolved.props.font_size, Some(size), "{step:?}");
		}
	}

	#[test]
	fn radii_and_motion_compile() {
		let _owner = crate::ui::testing::owner();
		for radius in [Radius::Sm, Radius::Lg, Radius::Xl, Radius::X2l, Radius::X3l] {
			drop(View().class(radius.class()));
		}
		drop(View().class(Radius::pill(36)));
		assert_eq!(Radius::pill(36), "rounded-[18px]");
		assert_eq!(Radius::pill(9), "rounded-[4.5px]");
		for motion in [Timing::Press, Timing::Quick, Timing::Sheet, Timing::Settle] {
			drop(View().class(motion.class()));
		}
	}

	#[test]
	fn the_mode_round_trips_through_the_app_appearance() {
		let _owner = crate::ui::testing::owner();
		for mode in Mode::ALL {
			assert_eq!(Mode::from_appearance(mode.appearance()), mode);
		}
		assert_eq!(Mode::from_appearance(Appearance::System), Mode::Night);
	}

	#[test]
	fn applying_a_mode_is_the_single_piece_of_state() {
		let _owner = crate::ui::testing::owner();
		Mode::Night.apply();
		assert_eq!(Mode::current(), Mode::Night);
		Mode::Paper.apply();
		init();
		assert_eq!(Mode::current(), Mode::Paper);
	}
}
