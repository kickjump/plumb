//! The sheet (phones) and the panel (wide screens), over one content API.
//!
//! A screen is written once as a [`SurfaceContent`]: an omnibox, a head that does not scroll, and
//! a body that does. [`sheet`] floats it at the bottom of a phone; [`Panel`] docks it on the left
//! of a wide screen, from 760 px up. [`floating`] renders both and lets the width pick, so a
//! screen never asks which one it is in.
//!
//! Both use a paper surface and a seeded Skribble outline with a lifted corner.
//!
//! # Detents
//!
//! A sheet sits at one of four heights: `peek` (196 px), `half` (54%), `tall` (82%, for claims)
//! and `full`. Tapping the handle moves to the next one. Dragging is a web enhancement the kit
//! does not need, because drag does not fire outside scroll views on every platform.
//!
//! Percentages are of the screen. The sheet keeps clear of the home indicator with the host's
//! bottom inset, which sits inside its detent, so a sheet on a phone with a home indicator is a
//! little shorter than the same detent on the web.

use leptoskit::prelude::*;

use super::controls::Divider;
use super::ink;
use super::theme::Timing;
use super::theme::classes;
use super::theme::color;

/// The width from which the sheet becomes a panel, in logical pixels.
pub const PANEL_FROM: u32 = 760;

/// How tall a sheet is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Detent {
	/// 196 px: enough to read a heading.
	Peek,
	/// 54% of the screen.
	#[default]
	Half,
	/// 82% of the screen. Claims open here.
	Tall,
	/// Everything below the omnibox.
	Full,
}

impl Detent {
	/// The detent a tap on the handle moves to: peek, half, full, and round to peek. A tall
	/// sheet counts as half, so it moves to full.
	#[must_use]
	pub const fn next(self) -> Self {
		match self {
			Self::Peek => Self::Half,
			Self::Half | Self::Tall => Self::Full,
			Self::Full => Self::Peek,
		}
	}

	/// The word screen readers hear in the handle's name.
	#[must_use]
	pub const fn label(self) -> &'static str {
		match self {
			Self::Peek => "peek",
			Self::Half => "half",
			Self::Tall => "tall",
			Self::Full => "full",
		}
	}

	/// The classes on the layer the sheet sits in: where it is anchored and how tall it is,
	/// bottom inset included. Only [`Full`](Self::Full) reaches up under the omnibox, with the
	/// top inset and 76 px, which is the omnibox's 8 + 56 and a 12 px gap.
	const fn layer(self) -> &'static str {
		match self {
			Self::Peek => "bottom-0 h-[204px]",
			Self::Half => "bottom-0 h-[54%]",
			Self::Tall => "bottom-0 h-[82%]",
			Self::Full => "top-0 bottom-0 pt-safe-offset-19",
		}
	}
}

/// What a floating surface holds. A screen builds this once, whatever the screen's width.
#[derive(Clone)]
pub struct SurfaceContent {
	/// The omnibox. Above the sheet on a phone; the first thing in the panel on a wide screen.
	pub omnibox: Option<Element>,
	/// The head: a title and a summary that stay put. Followed by a divider.
	pub head: Option<Element>,
	/// The body, in a scroll view.
	pub body: Element,
	/// Separate slips on the desktop home screen.
	pub loose: bool,
	/// Names the content below the phone fold.
	pub more: Option<&'static str>,
}

impl SurfaceContent {
	/// Content with a body and nothing else.
	#[must_use]
	pub const fn new(body: Element) -> Self {
		Self {
			omnibox: None,
			head: None,
			body,
			loose: false,
			more: None,
		}
	}

	/// Shows the desktop home catalogue as separate slips.
	pub fn loose(mut self) -> Self {
		self.loose = true;
		self
	}

	/// With an omnibox.
	#[must_use]
	pub fn omnibox(mut self, omnibox: Element) -> Self {
		self.omnibox = Some(omnibox);
		self
	}

	/// With a head.
	#[must_use]
	pub fn head(mut self, head: Element) -> Self {
		self.head = Some(head);
		self
	}

	/// Keeps a cue visible while the rest of a claim can scroll.
	#[must_use]
	pub fn more(mut self, label: &'static str) -> Self {
		self.more = Some(label);
		self
	}
}

/// The head, a divider, and the scrolling body: the same inside a sheet and a panel.
fn inner(head: Option<Element>, body: Element, head_top: &str) -> Vec<Element> {
	let mut parts = Vec::with_capacity(3);
	if let Some(head) = head {
		parts.push(
			View()
				.class(classes(&["px-4 pb-3", head_top]))
				.test_id("surface-head")
				.child(head),
		);
		parts.push(Divider(0));
	}
	parts.push(
		ScrollView()
			.class("flex-1 min-h-0")
			.test_id("surface-body")
			.child(body),
	);
	parts
}

/// The paper box and its drawn outline.
fn card(extra: &str) -> Element {
	View()
		.class(classes(&[
			"flex-col overflow-hidden",
			color::SURFACE.bg,
			extra,
		]))
		.child(ink::frame(
			450.0,
			720.0,
			ink::SHEET,
			ink::seed("investigation slip"),
			None,
		))
}

/// The omnibox over a phone's sheet: 12 px from each side, below the top inset.
fn floating_omnibox(omnibox: Element) -> Element {
	View()
		.class("absolute top-0 left-3 right-3 pt-safe-offset-2")
		.test_id("sheet-omnibox")
		.child(omnibox)
}

/// The handle: a 40 × 4 grab bar, and over it an 88 × 44 pressable that moves to the next
/// detent.
fn handle(detent: RwSignal<Detent>) -> Element {
	let current = detent.get();
	View()
		.class("relative items-center justify-center h-6")
		.child(View().class(classes(&["w-10 h-1 rounded-[2px]", color::EDGE.bg])))
		.child(
			Pressable(format!("Resize sheet ({})", current.label()))
				.class("absolute top-0 left-1/2 w-[88px] h-11 -ml-[44px]")
				.test_id("sheet-handle")
				.on_press(move || detent.update(|detent| *detent = detent.next())),
		)
}

/// The sheet's own box, without the omnibox: handle, head, divider and body.
fn sheet_box(detent: RwSignal<Detent>, content: SurfaceContent) -> Element {
	let cue = content.more.map(|label| {
		View()
			.class(classes(&["px-4 py-2 justify-center", color::SURFACE.bg]))
			.test_id("sheet-more")
			.child(Text(label).class(classes(&["text-xs", color::INK_2.text])))
	});
	card("flex-1")
		.test_id("sheet")
		.class(Timing::Sheet.class())
		.layout_transition(Timing::Sheet.curve())
		.child(handle(detent))
		.children(inner(content.head, content.body, "pt-0"))
		.children(cue)
}

/// The omnibox and the layer a sheet sits in. `extra` is added to both, to hide them on wide
/// screens.
fn sheet_parts(detent: RwSignal<Detent>, content: SurfaceContent, extra: &str) -> Vec<Element> {
	let SurfaceContent {
		omnibox,
		head,
		body,
		more,
		..
	} = content;
	let layer = View()
		.class(classes(&[
			"absolute left-0 right-0 px-2 pb-safe-offset-2",
			detent.get().layer(),
			extra,
		]))
		.test_id("sheet-layer")
		.child(sheet_box(
			detent,
			SurfaceContent {
				omnibox: None,
				head,
				body,
				loose: false,
				more,
			},
		));
	omnibox
		.map(|omnibox| floating_omnibox(omnibox).class(extra))
		.into_iter()
		.chain([layer])
		.collect()
}

/// A bottom sheet for phones. Tap the handle to change the detent; `detent` holds it.
///
/// It positions itself against the screen it is placed in, so give that screen a height
/// (`min-h-screen`). The omnibox, if any, floats above the sheet.
// A sheet is two siblings, the omnibox and the sheet, so it returns a `Fragment`, which a
// `#[component]` cannot. That makes it a plain function, like the other helpers that collect
// elements.
pub fn sheet(detent: RwSignal<Detent>, content: SurfaceContent) -> Fragment {
	sheet_parts(detent, content, "").into_iter().collect()
}

/// The panel, with `extra` classes on its root.
fn home_panel(content: SurfaceContent, extra: &str) -> Element {
	use plumb_engine::Verdict;

	use super::bob::PlumbBob;
	use super::lettering;

	View()
		.class(format!("absolute left-6 top-6 bottom-6 w-[450px] {extra}"))
		.test_id("panel")
		.child(
			View()
				.class("flex-row items-center gap-3 pb-3")
				.child(
					View()
						.class("relative h-11 w-11 justify-center items-center")
						.child(ink::ellipse(
							44.0,
							44.0,
							ink::tone(color::ON_GLOBE),
							Some(ink::THEME.paper()),
							11,
						))
						.child(PlumbBob(Verdict::CantTell, 27, None)),
				)
				.child(lettering::lettering("Plumb".into(), 32, color::ON_GLOBE)),
		)
		.children(content.omnibox)
		.child(
			ScrollView()
				.class("flex-1 min-h-0")
				.test_id("surface-body")
				.child(content.body),
		)
}

fn panel(content: SurfaceContent, wide: bool, extra: &str) -> Element {
	if content.loose {
		return home_panel(content, extra);
	}
	let width = if wide { "w-[620px]" } else { "w-[450px]" };
	let mut panel =
		card(&format!("absolute left-6 top-6 bottom-6 {width} {extra}")).test_id("panel");
	if let Some(omnibox) = content.omnibox {
		panel = panel.child(View().class("m-3").child(omnibox));
	}
	panel.children(inner(content.head, content.body, "pt-1"))
}

/// A panel for wide screens: 440 px docked left, 16 px from the edges, with the omnibox inside
/// at the top. `wide` makes it 620 px, for the evidence matrix.
#[component]
pub fn Panel(content: SurfaceContent, wide: bool) -> Element {
	panel(content, wide, "")
}

/// Both layouts, with the screen's width choosing: a [`sheet`] below 760 px and a [`Panel`] from
/// 760 px up. The content is built once and shown in whichever the width picks; the other is not
/// laid out, so a screen reader meets it once.
// Three siblings, so a `Fragment`, as for [`sheet`].
pub fn floating(detent: RwSignal<Detent>, content: SurfaceContent, wide_panel: bool) -> Fragment {
	sheet_parts(detent, content.clone(), "min-[760px]:hidden")
		.into_iter()
		.chain([panel(content, wide_panel, "hidden min-[760px]:flex")])
		.collect()
}

#[cfg(test)]
mod tests {
	use leptoskit_testing::Finder;
	use leptoskit_testing::Queries;
	use leptoskit_testing::WidgetTester;

	use super::*;

	fn content() -> SurfaceContent {
		SurfaceContent::new(View().child(Text("Claim one")).child(Text("Claim two")))
			.head(Text("Starship flight"))
			.omnibox(Text("Omnibox").test_id("omnibox-stand-in").class("h-14"))
	}

	fn screen(inner: impl Fn() -> Fragment + 'static) -> impl FnMut() -> Element {
		move || View().class("relative w-full h-screen").children(inner())
	}

	fn one(element: Element) -> Fragment {
		Fragment::new().with(element)
	}

	#[test]
	fn the_detents_cycle_peek_half_full_and_tall_counts_as_half() {
		let _owner = crate::ui::testing::owner();
		assert_eq!(Detent::Peek.next(), Detent::Half);
		assert_eq!(Detent::Half.next(), Detent::Full);
		assert_eq!(Detent::Full.next(), Detent::Peek);
		assert_eq!(Detent::Tall.next(), Detent::Full);
		assert_eq!(Detent::default(), Detent::Half);
	}

	#[test]
	fn tapping_the_handle_cycles_the_detents_and_the_handle_names_the_next_stop() {
		let _owner = crate::ui::testing::owner();
		let detent = RwSignal::new(Detent::Peek);
		let mut tester = WidgetTester::new(screen(move || sheet(detent, content())), 390.0, 844.0)
			.expect("the sheet lays out");
		let height = |tester: &WidgetTester| {
			tester
				.find(&Finder::test_id("sheet"))
				.expect("sheet")
				.frame
				.height
		};
		tester
			.get_by_label("Resize sheet (peek)")
			.expect("the handle names the detent");
		assert!(
			(height(&tester) - 196.0).abs() < 1.0,
			"peek is 196 px: {}",
			height(&tester)
		);

		tester
			.tap(&Finder::test_id("sheet-handle"))
			.expect("handle");
		assert_eq!(detent.get(), Detent::Half);
		tester.pump();
		tester.get_by_label("Resize sheet (half)").expect("renamed");
		assert!(
			(height(&tester) - (0.54 * 844.0 - 8.0)).abs() < 1.5,
			"half: {}",
			height(&tester)
		);

		tester
			.tap(&Finder::test_id("sheet-handle"))
			.expect("handle");
		assert_eq!(detent.get(), Detent::Full);
		tester.pump();
		assert!(
			(height(&tester) - (844.0 - 76.0 - 8.0)).abs() < 1.5,
			"full reaches the omnibox: {}",
			height(&tester)
		);

		tester
			.tap(&Finder::test_id("sheet-handle"))
			.expect("handle");
		assert_eq!(detent.get(), Detent::Peek);
	}

	#[test]
	fn the_tall_detent_is_taller_than_half() {
		let _owner = crate::ui::testing::owner();
		let detent = RwSignal::new(Detent::Tall);
		let tester = WidgetTester::new(screen(move || sheet(detent, content())), 390.0, 844.0)
			.expect("the sheet lays out");
		let tall = tester
			.find(&Finder::test_id("sheet"))
			.expect("sheet")
			.frame
			.height;
		assert!((tall - (0.82 * 844.0 - 8.0)).abs() < 1.5, "{tall}");
	}

	#[test]
	fn the_handle_is_an_88_by_44_target() {
		let _owner = crate::ui::testing::owner();
		let detent = RwSignal::new(Detent::Half);
		let tester = WidgetTester::new(screen(move || sheet(detent, content())), 390.0, 844.0)
			.expect("the sheet lays out");
		let handle = tester
			.find(&Finder::test_id("sheet-handle"))
			.expect("handle");
		assert!(
			(handle.frame.width - 88.0).abs() < 0.5 && (handle.frame.height - 44.0).abs() < 0.5
		);
	}

	#[test]
	fn the_sheet_floats_inset_with_the_omnibox_above_it() {
		let _owner = crate::ui::testing::owner();
		let detent = RwSignal::new(Detent::Half);
		let tester = WidgetTester::new(screen(move || sheet(detent, content())), 390.0, 844.0)
			.expect("the sheet lays out");
		let sheet = tester.find(&Finder::test_id("sheet")).expect("sheet");
		assert!(
			(sheet.frame.x - 8.0).abs() < 0.5,
			"8 px from the left: {:?}",
			sheet.frame
		);
		assert!((sheet.frame.width - 374.0).abs() < 0.5);
		assert!(
			(sheet.frame.y + sheet.frame.height - 836.0).abs() < 0.5,
			"8 px from the bottom: {:?}",
			sheet.frame
		);
		let omnibox = tester
			.find(&Finder::test_id("omnibox-stand-in"))
			.expect("omnibox");
		assert!(omnibox.frame.y + omnibox.frame.height < sheet.frame.y);
		assert!((omnibox.frame.x - 12.0).abs() < 0.5, "{:?}", omnibox.frame);
		tester.get_by_text("Starship flight").expect("head");
		tester.get_by_text("Claim two").expect("body");
	}

	#[test]
	fn the_panel_docks_left_at_450_and_holds_the_omnibox_inside() {
		let _owner = crate::ui::testing::owner();
		let tester = WidgetTester::new(screen(|| one(Panel(content(), false))), 1440.0, 900.0)
			.expect("the panel lays out");
		let panel = tester.find(&Finder::test_id("panel")).expect("panel");
		assert!((panel.frame.x - 24.0).abs() < 0.5 && (panel.frame.y - 24.0).abs() < 0.5);
		assert!((panel.frame.width - 450.0).abs() < 0.5, "{:?}", panel.frame);
		assert!(
			(panel.frame.height - 852.0).abs() < 0.5,
			"24 px from top and bottom"
		);
		let omnibox = tester
			.find(&Finder::test_id("omnibox-stand-in"))
			.expect("omnibox");
		assert!(omnibox.frame.x >= panel.frame.x && omnibox.frame.y >= panel.frame.y);
		assert!(
			tester
				.query_by_label("Resize sheet (half)")
				.expect("one query")
				.is_none(),
			"no handle"
		);
	}

	#[test]
	fn the_wide_panel_is_620() {
		let _owner = crate::ui::testing::owner();
		let tester = WidgetTester::new(screen(|| one(Panel(content(), true))), 1440.0, 900.0)
			.expect("the panel lays out");
		let panel = tester.find(&Finder::test_id("panel")).expect("panel");
		assert!((panel.frame.width - 620.0).abs() < 0.5);
	}

	#[test]
	fn one_content_value_serves_the_sheet_below_760_and_the_panel_from_760() {
		let _owner = crate::ui::testing::owner();
		let detent = RwSignal::new(Detent::Half);
		let make = move || floating(detent, content(), false);
		let phone = WidgetTester::new(screen(make), 390.0, 844.0).expect("lays out");
		assert!(phone.find(&Finder::test_id("sheet")).is_ok());
		assert!(
			phone
				.query_by_text("Claim one")
				.expect("one query")
				.is_some(),
			"the body shows once"
		);

		let desktop = WidgetTester::new(screen(make), 1440.0, 900.0).expect("lays out");
		assert!(desktop.find(&Finder::test_id("panel")).is_ok());
		assert!(
			desktop
				.query_by_text("Claim one")
				.expect("one query")
				.is_some(),
			"the body shows once"
		);
		assert!(
			desktop
				.query_by_label("Resize sheet (half)")
				.expect("one query")
				.is_none()
		);

		// Exactly 760 px is wide.
		let edge = WidgetTester::new(screen(make), 760.0, 900.0).expect("lays out");
		assert!(edge.find(&Finder::test_id("panel")).is_ok());
		let below = WidgetTester::new(screen(make), 759.0, 900.0).expect("lays out");
		assert!(below.find(&Finder::test_id("sheet")).is_ok());
	}

	#[test]
	fn the_sheet_outline_covers_the_paper() {
		let _owner = crate::ui::testing::owner();
		let detent = RwSignal::new(Detent::Half);
		let tester = WidgetTester::new(screen(move || sheet(detent, content())), 390.0, 844.0)
			.expect("the sheet lays out");
		let sheet = tester.find(&Finder::test_id("sheet")).expect("sheet");
		let outline = tester
			.find(&Finder::test_id("plumb-ink-layer"))
			.expect("the sheet has a Skribble outline");
		assert_eq!(outline.frame, sheet.frame);
		assert_eq!(sheet.props.background, Color::hex(color::SURFACE.paper));
	}

	#[test]
	fn the_body_is_a_scroll_view_so_the_head_stays_put() {
		let _owner = crate::ui::testing::owner();
		let detent = RwSignal::new(Detent::Half);
		let tester = WidgetTester::new(screen(move || sheet(detent, content())), 390.0, 844.0)
			.expect("the sheet lays out");
		let body = tester.find(&Finder::test_id("surface-body")).expect("body");
		assert_eq!(body.kind, NativeKind::ScrollView);
		let head = tester.find(&Finder::test_id("surface-head")).expect("head");
		assert_ne!(head.kind, NativeKind::ScrollView);
	}
}

/// Pixel bounds the globe can use without drawing essential points beneath a surface.
#[cfg(all(target_arch = "wasm32", feature = "web", not(feature = "extension")))]
pub(crate) fn globe_insets(
	[width, height]: [f64; 2],
	detent: Detent,
	wide_panel: bool,
) -> crate::globe::Insets {
	use crate::globe::Insets;

	if width >= f64::from(PANEL_FROM) {
		return Insets {
			left: if wide_panel { 662.0 } else { 492.0 },
			top: 64.0,
			right: 28.0,
			bottom: 24.0,
		};
	}
	Insets {
		top: if detent == Detent::Tall { 76.0 } else { 172.0 },
		bottom: match detent {
			Detent::Peek => 210.0,
			Detent::Half => height * 0.54 + 8.0,
			Detent::Tall => height * 0.82 + 8.0,
			Detent::Full => height - 68.0,
		},
		left: 24.0,
		right: 24.0,
	}
}
