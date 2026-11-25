//! Paper controls and caption slip for the globe walkthrough.

use leptoskit::prelude::*;

use super::controls::Divider;
use super::ink;
use super::investigation::Caption;
use super::investigation::CopyText;
use super::investigation::globe_status;
use super::theme::classes;
use super::theme::color;

/// The walkthrough has a caption slip and no draggable investigation sheet.
#[component]
pub(crate) fn WalkthroughFrame(
	controls: Element,
	stops: Vec<Element>,
	head: Option<Element>,
	caption: Element,
	transport: Vec<Element>,
	pins: Vec<Element>,
) -> Element {
	let frame = View()
		.id("plumb-investigation")
		.class("relative h-screen flex-1 overflow-hidden");
	#[cfg(not(all(feature = "web", not(feature = "extension"))))]
	let frame = frame.child(crate::globe::GlobeViewport());
	#[cfg(all(feature = "web", not(feature = "extension")))]
	let frame = frame.child(
		View()
			.id("plumb-map-leaders")
			.class("absolute inset-0")
			.aria_hidden(true),
	);

	frame
		.children(globe_status())
		.children(pins)
		.child(
			paper("absolute top-2 left-2 right-2 pt-safe p-2 min-[760px]:top-6 min-[760px]:bottom-6 min-[760px]:left-6 min-[760px]:right-auto min-[760px]:w-[272px] min-[760px]:p-4", "walkthrough-stops")
				.child(controls)
				.child(
					ScrollView().class("min-[760px]:flex-1").test_id("walkthrough-stop-list")
						.child(View().class("flex-row min-[760px]:flex-col").children(stops))
				)
		)
		.child(
			paper("absolute top-[52%] bottom-2 left-2 right-2 pb-safe-offset-2 min-[760px]:top-[53%] min-[760px]:left-auto min-[760px]:right-6 min-[760px]:bottom-6 min-[760px]:w-[420px]", "walkthrough-caption")
				.children(head)
				.child(
					ScrollView().id("plumb-walkthrough-copy").class("flex-1").child(caption)
				)
				.child(Divider(0))
				.child(View().class("flex-row flex-wrap items-center gap-1 px-2 pt-1").children(transport))
		)
}

fn paper(extra: &str, id: &'static str) -> Element {
	View()
		.class(classes(&["overflow-hidden", color::SURFACE.bg, extra]))
		.test_id(id)
		.child(ink::frame(420.0, 400.0, ink::SHEET, ink::seed(id), None))
}

pub(crate) fn stop_label(label: String, selected: bool) -> Element {
	let mark = if selected {
		color::INK.bg
	} else {
		color::EDGE.bg
	};
	View()
		.class(classes(&[
			"w-11 min-h-11 shrink-0 justify-center px-1 min-[760px]:w-full min-[760px]:px-2",
			if selected {
				color::SURFACE_2.bg
			} else {
				color::SURFACE.bg
			},
		]))
		.child(View().class(classes(&["h-1 rounded-[2px] min-[760px]:hidden", mark])))
		.child(CopyText(label).class("hidden min-[760px]:flex"))
}

pub(crate) fn citation_label(title: String) -> Element {
	CopyText(title).class("font-semibold")
}

pub(crate) fn notice(text: &'static str) -> Element {
	View()
		.class(classes(&[
			"self-start rounded-[2px] px-2 py-1",
			color::SURFACE_2.bg,
		]))
		.child(Caption(text.into()))
}
