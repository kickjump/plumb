//! Shared building blocks for home, case, claim and their loading states.

use leptoskit::prelude::*;
use plumb_engine::Verdict;
use plumb_shared::case::EventTime;
use plumb_shared::records::CaseSummary;

use super::bob::PlumbBob;
use super::claim_row::ClaimRowSkeleton;
use super::controls::ActionButton;
use super::controls::ButtonKind;
use super::icon::Glyph;
use super::icon::Icon;
use super::sheet::Detent;
use super::sheet::SurfaceContent;
use super::sheet::floating;
use super::theme::Radius;
use super::theme::Step;
use super::theme::Tone;
use super::theme::Weight;
use super::theme::classes;
use super::theme::color;
use super::verdict;

#[component]
pub fn InvestigationFrame(
	detent: RwSignal<Detent>,
	content: SurfaceContent,
	wide: bool,
	moment: Option<Element>,
	pins: Vec<Element>,
) -> Element {
	let frame = View()
		.id("plumb-investigation")
		.class("relative h-screen flex-1 overflow-hidden");
	#[cfg(not(all(feature = "web", not(feature = "extension"))))]
	let frame = frame.child(crate::globe::GlobeViewport());
	frame
		.children(globe_status())
		.children(pins)
		.children(moment)
		.children(floating(detent, content, wide))
}

fn globe_status() -> Option<Element> {
	let status = crate::globe::GlobeHandle::current()?
		.availability()
		.message();
	(!status.is_empty()).then(|| GlobeStatus(status))
}

#[component]
fn GlobeStatus(message: &'static str) -> Element {
	Status(message).id("plumb-globe-status").class(classes(&[
		"absolute top-36 left-4 right-4 min-[760px]:left-[472px]",
		Step::Sm.class(),
		color::ON_GLOBE.text,
	]))
}

#[component]
pub fn Title(text: String) -> Element {
	Heading(1, text).class(classes(&[
		Step::Xl.class(),
		Weight::Bold.class(),
		Tone::Ink.class(),
	]))
}

#[component]
pub fn ClaimTitle(text: String) -> Element {
	Heading(1, text).class(classes(&[
		Step::Base.class(),
		Weight::Semibold.class(),
		Tone::Ink.class(),
	]))
}

#[component]
pub fn CopyText(text: String) -> Element {
	Text(text).class(classes(&[Step::Sm.class(), Tone::Ink2.class()]))
}

#[component]
pub fn Caption(text: String) -> Element {
	Text(text).class(classes(&[Step::Xs.class(), Tone::Ink3.class()]))
}

#[component]
pub fn Section(title: String, items: Vec<Element>) -> Element {
	View()
		.class("gap-1")
		.child(Heading(2, title).class(classes(&[
			Step::Sm.class(),
			Weight::Bold.class(),
			Tone::Ink.class(),
		])))
		.children(items)
}

#[component]
pub fn Body(children: Vec<Element>) -> Element {
	View().class("gap-4 px-4 pb-4 pt-2").children(children)
}

#[component]
pub fn Inset(children: Vec<Element>) -> Element {
	View()
		.class(classes(&[
			"gap-2 p-4",
			Radius::Lg.class(),
			color::SURFACE_2.bg,
		]))
		.children(children)
}

#[component]
pub fn Loading(message: String) -> Element {
	View()
		.class("gap-2")
		.child(Status(message).class(classes(&["px-4", Step::Sm.class(), Tone::Ink2.class()])))
		.child(ClaimRowSkeleton(75))
		.child(ClaimRowSkeleton(65))
}

#[component]
pub fn Problem(message: String, retry: impl Fn() + Send + Sync + 'static) -> Element {
	Body(vec![
		Alert(message).class(classes(&[Step::Sm.class(), Tone::Ink.class()])),
		ActionButton("Try again".into(), ButtonKind::Secondary, true, retry),
	])
}

#[component]
pub fn BobStrip(verdicts: Vec<Verdict>) -> Element {
	View().class("flex-row flex-wrap items-center").children(
		verdicts
			.into_iter()
			.map(|verdict| PlumbBob(verdict, 24, None)),
	)
}

#[component]
pub fn CaseCard(case: CaseSummary, open: impl Fn() + Send + Sync + 'static) -> Element {
	let counts = case.verdicts;
	let verdicts = [
		(Verdict::Holds, counts.holds),
		(Verdict::Strained, counts.strained),
		(Verdict::Breaks, counts.breaks),
		(Verdict::CantTell, counts.cant_tell),
	]
	.into_iter()
	.flat_map(|(verdict, count)| std::iter::repeat_n(verdict, count as usize))
	.collect();
	Pressable(case.title.clone())
		.class(classes(&[
			"gap-1 p-3 border",
			Radius::Lg.class(),
			color::LINE.border,
			color::SURFACE_2.active_bg,
		]))
		.on_press(open)
		.child(
			View()
				.class("flex-row items-start justify-between gap-2")
				.child(Text(case.title).class(classes(&[
					"flex-1",
					Step::Base.class(),
					Weight::Semibold.class(),
					Tone::Ink.class(),
				])))
				.child(BobStrip(verdicts)),
		)
		.child(CopyText(case.summary))
		.child(Caption(case.place.label))
}

#[component]
pub fn MapPin(
	id: String,
	label: String,
	name: String,
	verdict: Verdict,
	open: impl Fn() + Send + Sync + 'static,
) -> Element {
	let colour = verdict::style(verdict).colour;
	Pressable(name)
		.id(id)
		.test_id("map-pin")
		.class(classes(&[
			"absolute left-0 top-0 min-w-11 min-h-11 items-center justify-center",
		]))
		.on_press(open)
		.child(
			View()
				.class(classes(&[
					"min-w-7 h-7 px-2 border-2 items-center justify-center",
					Radius::pill(28).as_str(),
					&format!("border-[{}]", colour.night),
					color::SLATE.bg,
				]))
				.child(Text(label).class(classes(&[
					Step::Xs.class(),
					Weight::Bold.class(),
					color::ON_GLOBE.text,
				]))),
		)
}

#[component]
pub fn MomentStamp(
	place: String,
	time: Option<EventTime>,
	wide_panel: bool,
	detent: Detent,
) -> Element {
	let position = if wide_panel {
		"min-[760px]:left-[652px]"
	} else {
		"min-[760px]:left-[472px]"
	};
	let phone = if detent == Detent::Full {
		"hidden min-[760px]:flex"
	} else {
		"flex"
	};
	let moment = time.map_or_else(
		|| "Moment not recorded".into(),
		|time| {
			time.end.map_or_else(
				|| time.start.format("%H:%M UTC · %a %d %b %Y").to_string(),
				|end| {
					format!(
						"{} to {}",
						time.start.format("%d %b %Y, %H:%M"),
						end.format("%d %b %Y, %H:%M UTC")
					)
				},
			)
		},
	);
	View()
		.class(classes(&[
			"absolute top-20 left-3 px-3 py-2 border flex-row items-center gap-2 min-[760px]:top-4",
			position,
			phone,
			Radius::Xl.class(),
			color::SURFACE.bg,
			color::RIM.border,
		]))
		.child(Icon(Glyph::Clock, 20, Tone::Ink2))
		.child(
			View()
				.class("gap-1")
				.child(Text(moment).class(classes(&[
					Step::Sm.class(),
					Weight::Bold.class(),
					Tone::Ink.class(),
				])))
				.child(Caption(place))
				.child(Caption("Globe imagery · July 2004".into())),
		)
}
