//! Shared building blocks for home, case, claim and their loading states.

use leptoskit::prelude::*;
use plumb_engine::Verdict;
use plumb_shared::case::EventTime;
use plumb_shared::records::CaseSummary;

use super::bob::Lean;
use super::bob::PlumbBob;
use super::claim_row::ClaimRowSkeleton;
use super::controls::ActionButton;
use super::controls::ButtonKind;
use super::icon::Glyph;
use super::icon::Icon;
use super::ink;
use super::lettering;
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
		"absolute top-36 left-4 right-4 min-[760px]:left-[492px]",
		Step::Sm.class(),
		color::ON_GLOBE.text,
	]))
}

#[component]
pub fn Title(text: String) -> Element {
	lettering::heading(text, 26, 1)
}

#[component]
pub fn ClaimTitle(text: String) -> Element {
	// One native heading avoids assembling two sets of outlines for long claims.
	#[cfg(all(target_arch = "wasm32", feature = "native"))]
	return Text(text)
		.role(leptoskit::native::Role::Heading)
		.aria_level(1)
		.class(classes(&[
			"text-lg min-[760px]:text-xl",
			Weight::Semibold.class(),
			Tone::Ink.class(),
		]));
	#[cfg(not(all(target_arch = "wasm32", feature = "native")))]
	View()
		.child(lettering::heading(text.clone(), 17, 1).class("min-[760px]:hidden"))
		.child(lettering::heading(text, 23, 1).class("hidden min-[760px]:flex"))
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
		.child(lettering::heading(title, 21, 2).child(ink::rod(ink::seed("heading"), 210.0)))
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
pub fn CaseCard(
	case: CaseSummary,
	uncomputed: usize,
	open: impl Fn() + Send + Sync + 'static,
) -> Element {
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
	let seed = ink::seed(&case.slug);
	Pressable(case.title.clone())
		.class(classes(&[
			"relative gap-2 p-3",
			color::SURFACE.bg,
			color::SURFACE_2.active_bg,
		]))
		.on_press(open)
		.child(ink::frame(400.0, 100.0, ink::NOTE, seed, None))
		.child(lettering::lettering(case.title, 25, color::INK))
		.child(CopyText(case.summary))
		.child(Caption(case.place.label))
		.child(BobStrip(verdicts))
		.children((uncomputed > 0).then(|| Caption(format!("{uncomputed} not yet computed"))))
}

#[component]
pub fn MapPin(
	id: String,
	label: String,
	name: String,
	verdict: Verdict,
	open: impl Fn() + Send + Sync + 'static,
) -> Element {
	let claim = label.bytes().all(|byte| byte.is_ascii_digit());
	let seed = ink::seed(&id);
	let marker = if claim {
		let (disc, label_ink) = if verdict == Verdict::CantTell {
			(ink::unverified_disc(), color::INK)
		} else {
			(
				ink::ellipse(
					32.0,
					32.0,
					ink::tone(color::SLATE),
					Some(ink::tone(verdict::style(verdict).wash)),
					seed,
				),
				color::SWIPE_INK,
			)
		};
		View()
			.class("relative w-8 h-8 items-center justify-center")
			.child(disc)
			.child(lettering::lettering(label, 17, label_ink))
	} else {
		View()
			.class(classes(&[
				"relative min-h-8 items-center justify-center px-3",
				color::SURFACE.bg,
			]))
			.child(ink::frame(
				160.0,
				32.0,
				ink::NOTE,
				seed,
				Some(ink::THEME.paper()),
			))
			.child(lettering::lettering(label, 16, color::INK))
	};
	Pressable(name)
		.id(id)
		.test_id("map-pin")
		.class("absolute left-0 top-0 min-w-11 min-h-11 items-center")
		.on_press(open)
		.child(marker)
}

#[component]
pub fn MomentStamp(
	place: String,
	time: Option<EventTime>,
	wide_panel: bool,
	detent: Detent,
) -> Element {
	let position = if wide_panel {
		"min-[760px]:left-[668px]"
	} else {
		"min-[760px]:left-[498px]"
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
	let globe = crate::globe::GlobeHandle::current();
	let imagery = globe.and_then(crate::globe::GlobeHandle::imagery);
	let web_viewport = cfg!(all(feature = "web", not(feature = "extension")));
	let image_caption = imagery.as_ref().map_or_else(
		|| {
			if web_viewport {
				match globe.map(crate::globe::GlobeHandle::availability) {
					Some(
						crate::globe::Availability::NoWebGpu
						| crate::globe::Availability::Unavailable,
					) => "Globe imagery unavailable".into(),
					_ => "Loading globe imagery…".into(),
				}
			} else {
				"Globe imagery · July 2004".into()
			}
		},
		|label| label.caption.clone(),
	);
	let photo_steps = globe.zip(imagery).and_then(|(globe, imagery)| {
		(imagery.previous || imagery.next).then(|| {
			View().class("flex-row gap-3").children(
				[
					(false, imagery.previous, "Earlier photo"),
					(true, imagery.next, "Later photo"),
				]
				.into_iter()
				.filter(|(_, available, _)| *available)
				.map(|(later, _, text)| {
					Pressable(text)
						.class("min-h-8 justify-center")
						.on_press(move || globe.step_ground_photo(later))
						.child(Caption(text.into()))
				}),
			)
		})
	});
	View()
		.id("plumb-map-moment")
		.class(classes(&[
			"absolute top-[68px] left-3 px-3 py-2 flex-row items-center gap-2 min-[760px]:top-6",
			if web_viewport {
				"max-w-[calc(100vw-1.5rem)] min-[760px]:max-w-72"
			} else {
				""
			},
			position,
			phone,
			color::SURFACE.bg,
		]))
		.child(ink::frame(240.0, 72.0, ink::NOTE, 72, None))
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
				.child(Caption(image_caption))
				.children(photo_steps),
		)
}

#[component]
pub fn BobRod(findings: Vec<(Option<Verdict>, Option<Lean>)>) -> Element {
	View().class("gap-1").child(ink::rod(493, 270.0)).child(
		View()
			.class("flex-row flex-wrap gap-x-2 gap-y-1")
			.children(findings.into_iter().map(|(verdict, lean)| {
				verdict.map_or_else(
					|| Caption("Not yet computed".into()),
					|verdict| {
						View()
							.class("items-center")
							.child(PlumbBob(verdict, 32, lean))
							.child(verdict::verdict_chip(verdict, false, false))
					},
				)
			})),
	)
}

#[component]
pub fn CatalogueNote(text: String) -> Element {
	View()
		.class(classes(&["px-3 py-2", color::SURFACE.bg]))
		.child(CopyText(text))
}

#[component]
pub fn PaperSwitch() -> Element {
	use super::theme::Mode;
	let (label, next) = match Mode::current() {
		Mode::Paper => ("Use dark paper", Mode::Night),
		Mode::Night => ("Use light paper", Mode::Paper),
	};
	ActionButton(label.into(), ButtonKind::Secondary, true, move || {
		next.apply()
	})
}
