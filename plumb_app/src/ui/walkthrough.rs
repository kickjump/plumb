//! Paper slips and navigation marks for a case walkthrough.

use leptoskit::prelude::*;
use plumb_engine::Verdict;

use super::controls::ActionButton;
use super::controls::ButtonKind;
use super::controls::Divider;
use super::ink;
use super::investigation::Caption;
use super::investigation::CopyText;
use super::investigation::globe_status;
use super::lettering;
use super::theme::classes;
use super::theme::color;

#[component]
#[allow(
	clippy::too_many_arguments,
	reason = "the player has separate layout regions"
)]
pub(crate) fn WalkthroughFrame(
	controls: Element,
	rail: Vec<Element>,
	list: Vec<Element>,
	moment: Option<Element>,
	head: Option<Element>,
	caption: Element,
	transport: Element,
	pins: Vec<Element>,
	inserted: bool,
	authored_stop: Option<usize>,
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

	let expanded = remember_keyed(&authored_stop, || false);
	let slip_top = if inserted {
		"top-[36%] min-[1000px]:top-[42%]"
	} else if authored_stop.is_some() && expanded.get() {
		"top-[34%] min-[1000px]:top-[48%]"
	} else {
		"top-[53%] min-[1000px]:top-[48%]"
	};
	let more = authored_stop.map(|ordinal| {
		ActionButton(
			if expanded.get() {
				"Show less".into()
			} else {
				format!("The rest of stop {ordinal}")
			},
			ButtonKind::Quiet,
			true,
			move || expanded.update(|shown| *shown = !*shown),
		)
		.aria_expanded(expanded.get())
		.class("mx-2 my-1 min-[1000px]:hidden")
		.test_id("walkthrough-more")
	});
	let phone_transport = paper(
		"shrink-0 p-2 pb-safe-offset-2 min-[1000px]:hidden",
		"walkthrough-transport",
	)
	.child(transport.clone());
	let desktop_transport = View()
		.class("hidden min-[1000px]:flex px-2 pb-2 pt-1")
		.child(Divider(0))
		.child(transport);
	frame
		.child(
			// The web globe writes visibility and transforms directly on each pin.
			// Keep those nodes from being recycled as any of the paper regions.
			View()
				.class("absolute inset-0")
				.test_id("walkthrough-pins")
				.children(pins),
		)
		.child(
			paper(
				"hidden min-[1000px]:flex absolute top-6 bottom-6 left-6 w-[450px] p-4",
				"walkthrough-stops",
			)
			.child(controls.clone())
			.child(
				ScrollView().class("hidden min-[1000px]:flex min-[1000px]:flex-1")
					.child(View().class("gap-1").children(list))
			)
		)
		.child(
			View().class("absolute top-3 left-3 right-3 min-[1000px]:top-6 min-[1000px]:left-[506px] min-[1000px]:right-6 gap-1")
				.test_id("walkthrough-top")
				.child(paper("pt-safe-offset-2 px-3 pb-2 min-[1000px]:hidden", "walkthrough-phone-header").child(controls))
				.child(paper("px-2", "walkthrough-rail").child(View().class("flex-row items-center gap-1").children(rail)))
				.children(moment.map(|element| paper("self-start px-2 py-1", "walkthrough-moment").child(element)))
		)
		.child(
			View()
				.class(format!("absolute bottom-3 left-3 right-3 gap-3 min-[1000px]:left-[506px] min-[1000px]:right-6 min-[1000px]:bottom-6 min-[1350px]:left-auto min-[1350px]:right-[8%] min-[1350px]:w-[720px] {slip_top}"))
				.test_id("walkthrough-slips")
				.child(
					paper("flex-1 min-h-0", "walkthrough-caption")
						.children(inserted.then(tapes))
						.children(head)
						.child(ScrollView().id("plumb-walkthrough-copy").class("flex-1").child(caption))
						.children(more)
						.child(desktop_transport)
				)
				.child(phone_transport)
		)
		.children(globe_status())
}

fn paper(extra: &str, id: &'static str) -> Element {
	View()
		.class(classes(&["overflow-hidden", color::SURFACE.bg, extra]))
		.test_id(id)
		.child(ink::frame(420.0, 400.0, ink::SHEET, ink::seed(id), None))
}

fn tapes() -> Element {
	View()
		.class("absolute top-0 left-4 right-4 h-3 flex-row justify-between")
		.aria_hidden(true)
		.children(["left tape", "right tape"].map(|name| {
			View().class("relative w-12 h-3").child(ink::frame(
				48.0,
				12.0,
				ink::NOTE,
				ink::seed(name),
				Some(ink::tone(color::SURFACE_2)),
			))
		}))
}

pub(crate) fn stop_label(
	label: String,
	detail: String,
	rows: Option<usize>,
	rail: bool,
	selected: bool,
) -> Element {
	let fill = if selected {
		color::SURFACE_2.bg
	} else {
		color::SURFACE.bg
	};
	if rail {
		let mark = if selected {
			color::INK.bg
		} else {
			color::EDGE.bg
		};
		let symbol = match rows {
			Some(count) => square(None, count == 0, true),
			None => View().class(classes(&["h-1 self-stretch rounded-[2px]", mark])),
		};
		return View()
			.class(classes(&[
				"min-h-11 justify-center items-center gap-1 px-1",
				fill,
			]))
			.child(symbol)
			.children(
				rows.is_none()
					.then(|| Caption(label.replace("Stop ", "")).class("hidden min-[1000px]:flex")),
			);
	}

	let (marker, title, indent) = match rows {
		Some(count) => {
			(
				square(None, count == 0, false),
				"Plumb inserts what doesn't fit".into(),
				"ml-4",
			)
		}
		None => {
			(
				Caption(label.replace("Stop ", "")).class("w-6 font-semibold tabular-nums"),
				label,
				"",
			)
		}
	};
	View()
		.class(classes(&[
			"min-h-11 flex-row items-start gap-2 px-2 py-2",
			fill,
			indent,
		]))
		.child(marker)
		.child(
			View()
				.class("flex-1 min-w-0 gap-1")
				.child(lettering::lettering(title, 16, color::INK))
				.child(CopyText(detail)),
		)
}

fn square(label: Option<String>, empty: bool, compact: bool) -> Element {
	let (size, geometry) = if compact {
		("w-4 h-4", 16.0)
	} else {
		("w-7 h-7", 28.0)
	};
	let border = if empty {
		ink::dashed_square()
	} else {
		ink::frame(
			geometry,
			geometry,
			ink::CONTROL,
			114,
			Some(ink::THEME.paper()),
		)
	};
	View()
		.class(classes(&[
			"relative shrink-0 items-center justify-center",
			size,
		]))
		.aria_hidden(true)
		.child(border)
		.children(label.map(|letter| lettering::lettering(letter, 15, color::INK)))
}

pub(crate) fn evidence_square(letter: Option<String>) -> Element {
	let empty = letter.is_none();
	square(letter, empty, false)
}

pub(crate) fn plot_tag(id: String, label: String, attribution: &'static str) -> Element {
	View()
		.id(id)
		.test_id("map-pin")
		.class(classes(&[
			"absolute left-0 top-0 max-w-[240px] px-2 py-1",
			color::SURFACE.bg,
		]))
		.child(ink::frame(160.0, 50.0, ink::NOTE, ink::seed(&label), None))
		.child(CopyText(label))
		.child(Caption(attribution.into()))
}

pub(crate) fn citation_label(title: String) -> Element {
	CopyText(title).class("font-semibold")
}

pub(crate) fn claim_citation(number: usize, title: String, verdict: Option<Verdict>) -> Element {
	let pen = verdict.map_or(color::INK, |verdict| super::verdict::style(verdict).colour);
	View()
		.class("flex-row items-center gap-2")
		.child(
			View()
				.class("relative w-7 h-7 shrink-0 items-center justify-center")
				.aria_hidden(true)
				.child(ink::ellipse(
					28.0,
					28.0,
					ink::tone(pen),
					Some(ink::THEME.paper()),
					number as i64,
				))
				.child(Caption(number.to_string())),
		)
		.child(CopyText(title).class("flex-1"))
}

pub(crate) fn notice(text: &'static str) -> Element {
	View()
		.class(classes(&[
			"self-start rounded-[2px] px-2 py-1",
			color::SURFACE_2.bg,
		]))
		.child(lettering::lettering(text.into(), 14, color::INK))
}
