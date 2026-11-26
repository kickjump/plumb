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

pub(super) fn globe_status() -> Option<Element> {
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
	const TAG_POSITION: &str = "absolute top-[68px] left-3 min-[760px]:top-6";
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
	let position = classes(&[TAG_POSITION, position, phone, color::SURFACE.bg]);
	if web_viewport {
		let expanded = remember_keyed(&(&place, &moment), || false);
		if let Some((globe, label)) = globe.zip(imagery) {
			if let Some(photo) = label.photograph {
				return GroundPhotoTag(position, place, photo, globe, expanded, detent);
			}
			if label.missing {
				return View()
					.id("plumb-map-moment")
					.class(classes(&[
						&position,
						"gap-2 px-4 py-3 max-w-[90%] min-[760px]:max-w-80",
					]))
					.child(ink::dashed_slip())
					.child(lettering::lettering(
						"No ground photograph".into(),
						19,
						color::INK,
					))
					.child(Caption("No ground photograph collected here".into()))
					.child(Caption(moment))
					.child(Caption(label.caption));
			}
		}
	}
	View()
		.id("plumb-map-moment")
		.class(classes(&[
			&position,
			"px-3 py-2 flex-row items-center gap-2",
			if web_viewport {
				"max-w-[90%] min-[760px]:max-w-72"
			} else {
				""
			},
		]))
		.child(ink::frame(240.0, 72.0, ink::NOTE, 72, None))
		.child(Icon(Glyph::Clock, 20, Tone::Ink2))
		.child(
			View()
				.class(if web_viewport {
					"gap-1 flex-1 min-w-0"
				} else {
					"gap-1"
				})
				.child(Text(moment).class(classes(&[
					Step::Sm.class(),
					Weight::Bold.class(),
					Tone::Ink.class(),
				])))
				.child(Caption(place))
				.child(Caption(image_caption)),
		)
}

#[component]
fn GroundPhotoTag(
	position: String,
	place: String,
	photo: crate::globe::PhotoReadout,
	globe: crate::globe::GlobeHandle,
	expanded: RwSignal<bool>,
	detent: Detent,
) -> Element {
	let open = expanded.get();
	let compact = detent == Detent::Tall;
	let full = if compact {
		"hidden min-[760px]:flex"
	} else {
		"flex"
	};
	let summary = Pressable("Open ground photograph details")
		.test_id("ground-photo-details")
		.class("px-3 py-2 items-start gap-1")
		.aria_pressed(open)
		.on_press(move || expanded.set(true))
		.child(
			View()
				.class(classes(&[full, "gap-1"]))
				.child(
					View()
						.class("flex-row items-center gap-2")
						.child(GapRing(photo.gap.clone()))
						.child(Caption(photo.relation.clone()).class("flex-1 min-w-0")),
				)
				.child(Text(photo.date.clone()).class(classes(&[
					Step::Sm.class(),
					Weight::Bold.class(),
					Tone::Ink.class(),
				])))
				.child(Caption(photo.moment.clone())),
		)
		.children(compact.then(|| {
			Caption(format!("{} · {}", photo.gap, photo.date)).class("min-[760px]:hidden")
		}))
		.child(Caption(format!("{} · {}", photo.source, photo.sharpness)))
		.child(Caption("Capture timeline and light".into()));
	let card = View()
		.id("plumb-map-moment")
		.class(classes(&[&position, "w-80 max-w-[90%]"]))
		.child(ink::frame(320.0, 132.0, ink::NOTE, 72, None))
		.child(summary)
		.children(photo.mixed.as_ref().map(|mix| {
			View()
				.test_id("ground-mixed-dates")
				.class("px-3 pb-2 gap-1")
				.child(Text("Two pictures, two dates").class(classes(&[
					Step::Sm.class(),
					Weight::Bold.class(),
					Tone::Ink.class(),
				])))
				.child(Caption(format!("Inside the dashed edge · {}", mix.inside)))
				.child(Caption(format!("Outside · {}", mix.outside)))
		}))
		.children(photo.shadows.then(|| {
			View()
				.class("px-3 pb-2 gap-1")
				.test_id("ground-shadow-labels")
				.child(Caption(format!(
					"Paper hatch · computed shadow for {}",
					photo.shadow_time
				)))
				.child(Caption(format!(
					"The photograph's own shadow · as photographed · {}",
					photo.source
				)))
		}));
	card.child(
		Modal(open)
			.aria_label("Ground photograph")
			.on_dismiss(move || expanded.set(false))
			.class("items-stretch justify-end bg-transparent p-3 min-[760px]:items-start min-[760px]:justify-start min-[760px]:p-6")
			.children(open.then(|| GroundPhotoDetails(place, photo, globe, expanded))),
	)
}

#[component]
fn GapRing(gap: String) -> Element {
	View()
		.class("relative shrink-0 min-w-24 h-11 items-center justify-center px-3")
		.child(ink::ellipse(126.0, 46.0, ink::THEME.ink(), None, 804))
		.child(lettering::lettering(gap, 24, color::INK))
}

#[component]
fn GroundPhotoDetails(
	place: String,
	photo: crate::globe::PhotoReadout,
	globe: crate::globe::GlobeHandle,
	expanded: RwSignal<bool>,
) -> Element {
	let computed = photo.shadows;
	let shadow_label = format!("Shadows for {}, computed", photo.shadow_time);
	let step = |later, date: Option<String>| {
		let direction = if later { "Later" } else { "Earlier" };
		let enabled = date.is_some();
		let label = date.map_or_else(
			|| format!("No {} photo", direction.to_ascii_lowercase()),
			|date| format!("{direction}: {date}"),
		);
		ActionButton(label, ButtonKind::Secondary, enabled, move || {
			globe.step_ground_photo(later)
		})
		.class("flex-1")
	};
	let light = Pressable(shadow_label.clone())
		.class("flex-row gap-2 items-center min-h-11")
		.test_id("ground-computed-shadows")
		.aria_pressed(computed)
		.on_press(move || globe.set_ground_shadows(!computed))
		.child(
			View()
				.class("relative w-7 h-7 items-center justify-center")
				.child(ink::frame(28.0, 28.0, ink::CONTROL, 927, None))
				.children(computed.then(|| Text("✓").class(color::INK.text))),
		)
		.child(Caption(shadow_label));
	View()
		.test_id("ground-photo-readout")
		.class(classes(&[
			"relative gap-3 overflow-scroll max-h-[56%] w-full min-[760px]:max-h-full min-[760px]:w-[452px] px-6 py-5",
			color::SURFACE.bg,
		]))
		.child(ink::frame(452.0, 680.0, ink::SHEET, 226, None))
		.child(Pressable("Close ground photograph")
			.test_id("ground-photo-close")
			.class("min-h-10 self-start justify-center")
			.on_press(move || expanded.set(false))
			.child(Caption("← Back to investigation".into())))
		.child(Caption(format!("Place · {place}")))
		.child(lettering::heading("Ground photograph".into(), 23, 2))
		.children(photo.mixed.as_ref().map(|mix| {
			View().class("relative px-3 py-2 gap-1")
				.child(ink::frame(402.0, 82.0, ink::NOTE, 133, None))
				.child(Caption("This view mixes two pictures.".into()))
				.child(Caption(format!("Inside the dashed edge · {}", mix.inside)))
				.child(Caption(format!("Outside · {}", mix.outside)))
		}))
		.child(Caption(format!("Moment · {}", photo.moment)))
		.child(Caption(format!("Photo · {}", photo.date)))
		.child(View().class("flex-row items-center gap-3").child(GapRing(photo.gap.clone())).child(Caption(photo.relation.clone()).class("flex-1 min-w-0")))
		.child(CaptureRuler(photo.timeline, photo.gap))
		.child(
			View()
				.class("flex-row gap-2")
				.child(step(false, photo.earlier))
				.child(step(true, photo.later)),
		)
		.child(Caption(
			"Stepping changes the photograph, never the moment.".into(),
		))
		.child(Caption(format!("{} · {}", photo.source, photo.sharpness)))
		.child(Caption(photo.cloud))
		.child(Caption(photo.credit))
		.child(lettering::lettering("Light".into(), 18, color::INK))
		.child(Caption(
			"The photograph keeps its own light, as photographed.".into(),
		))
		.child(light)
		.child(Caption(format!(
			"{} · paper hatch from map heights",
			photo.solar_position
		)))
}

#[component]
fn CaptureRuler(strip: crate::globe::CaptureStrip, gap: String) -> Element {
	use leptoskit_skribble::skribble_core::InkDrawing;
	use leptoskit_skribble::skribble_core::InkScaling;

	let mut drawing = InkDrawing::new(320.0, 69.0, InkScaling::Stretch);
	let pen = ink::THEME.ink();
	let moment = strip.moment;
	let photo = strip.photo;
	drawing.push_fill(
		format!("M{} 30h8v24h-8Z", photo - 4),
		ink::tone(color::SURFACE_2),
	);
	let mut marks = String::new();
	for (start, end, height) in strip.marks {
		use std::fmt::Write as _;
		let _ = write!(
			marks,
			"M{} 54L{start} {}H{end}L{} 54Z",
			start - 1,
			54 - height,
			end + 1
		);
	}
	drawing.push_fill(marks, pen);
	drawing.push_stroke(
		"M15 54Q105 55 175 54T305 54 M15 54v4 M88 54v4 M160 54v4 M232 54v4 M305 54v4".into(),
		pen,
		ink::NOTE,
	);
	let mut span = format!("M{photo} 8v7 M{moment} 8v7");
	let (first, last) = (photo.min(moment), photo.max(moment));
	for x in (first..last).step_by(8) {
		use std::fmt::Write as _;
		let _ = write!(span, "M{x} 11H{}", (x + 4).min(last));
	}
	drawing.push_stroke(span, pen, ink::NOTE);
	drawing.push_fill(
		format!("M{} 54a10 10 0 1 1 20 0a10 10 0 1 1 -20 0Z", moment - 10),
		ink::THEME.paper(),
	);
	drawing.push_stroke(
		format!(
			"M{} 54a10 10 0 1 1 20 0a10 10 0 1 1 -20 0Z M{} 50q-7 -3 -7 4t7 4",
			moment - 10,
			moment + 3
		),
		pen,
		ink::CONTROL,
	);
	View()
		.test_id("ground-capture-strip")
		.class("gap-1")
		.child(View().class("items-end").child(Caption(if gap == "Within range" { gap } else { format!("{gap} apart") })))
		.child(View().class("relative h-16").child(leptoskit_skribble::ink::layer(&drawing).aria_hidden(true)))
		.child(View().class("flex-row justify-between").child(Caption(strip.start)).child(Caption(strip.end)))
		.child(Caption("Each mark is a collected photograph. The taller the mark, the sharper the photograph. The ringed C is the selected moment.".into()))
}

#[cfg(test)]
mod ground_photo_tests {
	use leptoskit_testing::Finder;
	use leptoskit_testing::WidgetTester;

	use super::*;
	use crate::globe::CaptureStrip;
	use crate::globe::GlobeHandle;
	use crate::globe::PhotoReadout;

	#[test]
	fn the_mobile_ground_tag_opens_the_capture_and_light_controls() {
		let _owner = crate::ui::testing::owner();
		crate::globe::provide();
		let globe = GlobeHandle::current().unwrap();
		let expanded = RwSignal::new(false);
		let photo = PhotoReadout {
			gap: "27 days".into(),
			relation: "27 d 5 h 31 m before the moment".into(),
			date: "17 Oct 2026, 17:16:41 UTC".into(),
			source: "Sentinel-2 MSI".into(),
			sharpness: "10 m a pixel".into(),
			cloud: "4.1% cloud over this cut-out".into(),
			credit: "Contains modified Copernicus Sentinel data 2026".into(),
			moment: "22:47:36 UTC · 13 Nov 2026".into(),
			shadow_time: "22:47 UTC".into(),
			solar_position: "Sun 10° up in the south-west".into(),
			shadows: false,
			earlier: Some("12 Oct 2026".into()),
			later: None,
			timeline: CaptureStrip {
				marks: vec![(15, 15, 18), (63, 63, 18)],
				moment: 305,
				photo: 63,
				start: "Oct 2026".into(),
				end: "Nov 2026".into(),
			},
			mixed: None,
		};
		let mut tester = WidgetTester::new(
			move || {
				GroundPhotoTag(
					"absolute top-[68px]".into(),
					"Starbase".into(),
					photo.clone(),
					globe,
					expanded,
					Detent::Tall,
				)
			},
			390.0,
			844.0,
		)
		.unwrap();
		tester
			.tap(&Finder::test_id("ground-photo-details"))
			.unwrap();
		assert!(
			tester
				.find(&Finder::test_id("ground-capture-strip"))
				.is_ok()
		);
		assert!(tester.find(&Finder::label("Earlier: 12 Oct 2026")).is_ok());
		// The light controls are below the scroll fold on a phone.
		assert!(tester.tree().contains("Shadows for 22:47 UTC, computed"));
		tester.tap(&Finder::test_id("ground-photo-close")).unwrap();
		assert!(!tester.tree().contains("Shadows for 22:47 UTC, computed"));
	}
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
