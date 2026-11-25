//! The kit gallery: every component in every state, in either theme.
//!
//! It is the living reference for the kit and the page a reviewer opens to see all of it at once.
//! The route is `/kit`. Every number in it is sample data, not a verified fact about any flight.
//!
//! The paper and night buttons at the top switch the whole app's appearance, which is the same
//! single piece of state every screen follows.

use leptoskit::prelude::*;
use plumb_engine::InputSpec;
use plumb_engine::Verdict;
use plumb_engine::finding::status_of;
use plumb_engine::unit::DisplayUnit;
use plumb_engine::unit::Unit;

use super::bob::Lean;
use super::bob::PlumbBob;
use super::claim_row::ClaimRow;
use super::claim_row::ClaimRowLoading;
use super::claim_row::ClaimRowModel;
use super::claim_row::ClaimRowSkeleton;
use super::controls::ActionButton;
use super::controls::ButtonKind;
use super::controls::Divider;
use super::controls::Pill;
use super::controls::PillGroup;
use super::controls::PillOption;
use super::controls::Skeleton;
use super::dial::Dial;
use super::dial::DialLegend;
use super::dial_state::DialState;
use super::dial_state::Flip;
use super::dial_state::PresetKind;
use super::dial_state::Zone;
use super::dial_state::format_number;
use super::icon::Glyph;
use super::icon::Icon;
use super::omnibox::Omnibox;
use super::omnibox::OmniboxAction;
use super::omnibox::OmniboxMode;
use super::readout::Goal;
use super::readout::Readout;
use super::readout::ReadoutModel;
use super::readout::ReadoutState;
use super::sheet::Detent;
use super::sheet::PANEL_FROM;
use super::sheet::Panel;
use super::sheet::SurfaceContent;
use super::sheet::sheet;
use super::theme::Mode;
use super::theme::Radius;
use super::theme::Space;
use super::theme::Step;
use super::theme::Timing;
use super::theme::Tone;
use super::theme::Weight;
use super::theme::classes;
use super::theme::color;
use super::verdict;
use super::verdict::VerdictChip;

fn text(content: impl IntoText, step: Step, weight: Weight, tone: Tone) -> Element {
	Text(content).class(classes(&[step.class(), weight.class(), tone.class()]))
}

fn heading(content: &str) -> Element {
	text(content, Step::Xl, Weight::Bold, Tone::Ink)
}

fn caption(content: &str) -> Element {
	text(content, Step::Xs, Weight::Normal, Tone::Ink3)
}

/// A labelled group of specimens.
fn section(title: &str, note: &str, children: Vec<Element>) -> Element {
	View()
		.class("gap-4")
		.child(View().class("gap-1").child(heading(title)).child(text(
			note,
			Step::Sm,
			Weight::Normal,
			Tone::Ink2,
		)))
		.children(children)
}

/// A specimen on a card with a caption underneath.
fn specimen(label: &str, content: Element) -> Element {
	View()
		.class("gap-2 w-full max-w-[460px]")
		.child(content)
		.child(caption(label))
}

/// A `surface` card: the ground components are designed for.
fn card() -> Element {
	View().class(classes(&[
		"border overflow-hidden",
		Radius::X2l.class(),
		color::SURFACE.bg,
		color::LINE.border,
	]))
}

/// The sample claims. Every number is illustrative.
fn claims() -> [ClaimRowModel; 5] {
	let row = |number, title: &str, difficulty: &str, place: &str, sources, verdict| {
		ClaimRowModel {
			number,
			title: title.into(),
			difficulty: difficulty.into(),
			place: place.into(),
			sources,
			verdict: Some(verdict),
		}
	};
	[
		row(
			1,
			"33 engines lifted the full stack off the pad",
			"Only breaks past what's been measured",
			"Starbase, Texas",
			3,
			Verdict::Holds,
		),
		row(
			2,
			"The booster came back and was caught by the tower arms",
			"Real uncertainty: crosswind at the tower decides it",
			"Starbase, Texas",
			4,
			Verdict::Strained,
		),
		row(
			3,
			"The ship reached space on a near-orbital path",
			"Only breaks past what's been measured",
			"Over the Atlantic",
			3,
			Verdict::Holds,
		),
		row(
			4,
			"The cargo was released into orbit",
			"Doesn't hold anywhere possible",
			"Off West Africa",
			2,
			Verdict::Breaks,
		),
		row(
			5,
			"The ship exploded during re-entry off the coast",
			"No physics to push. Evidence decides this one.",
			"Indian Ocean",
			5,
			Verdict::CantTell,
		),
	]
}

fn thrust_input() -> InputSpec {
	let mut input = InputSpec::quantity(
		"thrust",
		"Thrust per engine",
		Unit::MegaNewton,
		(1.0e6, 3.0e6),
		(1.8e6, 2.3e6, 2.6e6),
	);
	input.reported = Some(2.3e6);
	input
}

fn wind_input() -> InputSpec {
	let mut input = InputSpec::quantity(
		"wind",
		"Crosswind at the tower",
		Unit::MetrePerSecond,
		(0.0, 80.0 / 3.6),
		(0.0, 30.0 / 3.6, 55.0 / 3.6),
	);
	input.display = Some(DisplayUnit {
		symbol: "km/h".to_owned(),
		scale: 3.6,
		offset: 0.0,
	});
	input.reported = Some(30.0 / 3.6);
	input
}

fn engines_input() -> InputSpec {
	let mut input = InputSpec::quantity(
		"engines",
		"Engines running",
		Unit::Count,
		(20.0, 36.0),
		(31.0, 33.0, 33.0),
	);
	input.reported = Some(33.0);
	input
}

/// An input shaped like a real one from the engine (the booster instrument's hover time): its
/// hard range is far wider than its plausible one. Built by hand rather than with
/// `plumb_engine::describe`, which would link every instrument into the gallery.
fn engine_input() -> InputSpec {
	InputSpec::quantity(
		"hover_time",
		"Time spent hovering at the catch",
		Unit::Second,
		(0.0, 120.0),
		(2.0, 8.0, 20.0),
	)
}

fn dial(input: &InputSpec) -> DialState {
	DialState::from_input(input).unwrap_or_else(|_| {
		DialState::from_input(&thrust_input()).expect("the sample thrust input is finite")
	})
}

/// Thrust ÷ weight for the sample claim: 33 engines against about 5,000 t of rocket.
fn thrust_to_weight(thrust_newtons: f64) -> f64 {
	33.0 * thrust_newtons / (5_000_000.0 * 9.806_65)
}

/// What the live readout makes of the thrust dial.
fn chart_example() -> Element {
	use leptoskit_skribble::charts::ChartTheme;
	use leptoskit_skribble::charts::LineSeries;
	use leptoskit_skribble::charts::WiredLineChart;

	use super::ink;

	WiredLineChart::builder()
		.series(LineSeries::Values(vec![8.0, 6.0, 4.0, 1.0, -2.0]))
		.width(280.0)
		.height(102.0)
		.seed(43)
		.theme(ChartTheme {
			background: ink::THEME.paper(),
			foreground: ink::THEME.ink(),
			grid: ink::tone(color::LINE),
			rise: ink::THEME.ink(),
			fall: ink::THEME.ink(),
			roughness: 0.9,
			stroke_width: ink::CONTROL,
			..ChartTheme::SKRIBBLE
		})
		.label("Illustrative time margin in seconds")
		.build()
}

fn live_readout(dial: &DialState) -> ReadoutModel {
	let twr = thrust_to_weight(dial.value());
	// The weight the engines must beat, over the lift they make: the engine's utilisation.
	let utilisation = 1.0 / twr;
	let verdict = status_of(utilisation);
	let lean = Lean::from_utilisation(utilisation);
	let metric = format_number(twr, 2);
	let unit = "thrust ÷ weight";
	let goal = Goal::Break;
	let beyond = dial.zone() == Zone::Beyond;
	let state = ReadoutState::classify(goal, verdict, dial.is_moved(), beyond);

	// The thrust at which the claim breaks, as a share of what was reported.
	let breaks_at = 5_000_000.0 * 9.806_65 / 33.0;
	let less = (1.0 - breaks_at / dial.spec().reported) * 100.0;
	let sentence = match state {
		ReadoutState::AtReported => {
			format!(
				"It only breaks if the engines made {less:.0}% less thrust than reported, beyond the measured range."
			)
		}
		_ => {
			format!(
				"Still {}. It only breaks if the engines made {less:.0}% less thrust than reported, beyond the measured range.",
				verdict.label().to_lowercase()
			)
		}
	};
	let moved = format!(
		"The engines made {:.0}% less thrust than reported",
		(1.0 - dial.value() / dial.spec().reported) * 100.0
	);
	match state {
		ReadoutState::FlippedInside => {
			ReadoutModel::flipped_inside(
				goal,
				verdict,
				lean,
				&metric,
				unit,
				&moved,
				"a static-fire thrust log for these engines",
			)
		}
		ReadoutState::FlippedPastEdge => {
			ReadoutModel::flipped_past_edge(
				goal,
				verdict,
				lean,
				&metric,
				unit,
				"Thrust per engine is beyond the measured range",
			)
		}
		_ => ReadoutModel::pushing(goal, state, verdict, lean, &metric, unit, &sentence),
	}
}

fn swatches() -> Element {
	let mode = Mode::current();
	View()
		.class("flex-row flex-wrap gap-3")
		.children(color::ALL.iter().map(|(name, token)| {
			View()
				.class("flex-row items-center gap-2 w-[200px]")
				.child(View().class(classes(&[
					"w-7 h-7 border",
					Radius::Lg.class(),
					token.bg,
					color::LINE.border,
				])))
				.child(
					View()
						.child(text(
							name.to_lowercase().replace('_', "-"),
							Step::Xs,
							Weight::Semibold,
							Tone::Ink,
						))
						.child(caption(token.hex(mode))),
				)
		}))
}

fn type_scale() -> Element {
	View().class("gap-2").children(
		[
			(Step::Xs, "xs · 12 / 16", Weight::Normal),
			(Step::Sm, "sm · 14 / 20", Weight::Normal),
			(Step::Base, "base · 16 / 24", Weight::Semibold),
			(Step::Lg, "lg · 18 / 24", Weight::Bold),
			(Step::Xl, "xl · 20 / 28", Weight::Bold),
			(Step::X2l, "2xl · 24 / 32", Weight::Bold),
			(Step::X4l, "4xl · 36 / 40", Weight::Bold),
		]
		.map(|(step, label, weight)| {
			View()
				.class("flex-row items-center gap-3")
				.child(caption(label).class("w-[104px]"))
				.child(text("Is it plumb?", step, weight, Tone::Ink))
		}),
	)
}

fn radii_and_space() -> Element {
	let radii = [
		(Radius::Sm, "3"),
		(Radius::Lg, "8"),
		(Radius::Xl, "12"),
		(Radius::X2l, "16"),
		(Radius::X3l, "24"),
	];
	let spaces = [
		Space::S1,
		Space::S2,
		Space::S3,
		Space::S4,
		Space::S6,
		Space::S8,
		Space::S12,
	];
	View()
		.class("gap-4")
		.child(
			View()
				.class("flex-row flex-wrap gap-3")
				.children(radii.map(|(radius, label)| {
					View()
						.class("items-center gap-1")
						.child(View().class(classes(&[
							"w-12 h-12 border",
							radius.class(),
							color::SURFACE_2.bg,
							color::EDGE.border,
						])))
						.child(caption(label))
				})),
		)
		.child(
			View()
				.class("flex-row flex-wrap items-end gap-3")
				.children(spaces.map(|space| {
					let px = space.px() as u32;
					View()
						.class("items-center gap-1")
						.child(View().class(classes(&[
							&format!("w-[{px}px] h-[{px}px]"),
							color::INK_2.bg,
						])))
						.child(caption(&px.to_string()))
				})),
		)
}

fn motion_table() -> Element {
	View().class("gap-1").children(
		[
			(Timing::Press, "press · 120 ms ease-out · the pressed state"),
			(
				Timing::Quick,
				"quick · 200 ms ease-out · the dial thumb, a chip swap",
			),
			(
				Timing::Sheet,
				"sheet · 320 ms cubic-bezier(.2,.8,.2,1) · a detent change",
			),
			(
				Timing::Settle,
				"settle · 600 ms ease-out · the bob settling (Rive)",
			),
		]
		.map(|(timing, label)| {
			debug_assert!(timing.millis() > 0);
			text(label, Step::Sm, Weight::Normal, Tone::Ink2)
		}),
	)
}

fn bobs() -> Element {
	let verdicts = verdict::ALL;
	View()
		.class("gap-6")
		.child(
			View()
				.class("flex-row flex-wrap items-end gap-6")
				.children(verdicts.map(|v| {
					View()
						.class("items-center gap-2")
						.child(PlumbBob(v, 120, None))
						.child(text(
							verdict::style(v).word,
							Step::Sm,
							Weight::Semibold,
							verdict::style(v).tone,
						))
				})),
		)
		.child(View().class("flex-row flex-wrap items-end gap-6").children(
			[96_u32, 48, 32, 24, 16].map(|size| {
				View()
					.class("gap-2")
					.child(caption(&format!("{size} px")))
					.child(
						View()
							.class("flex-row items-end gap-2")
							.children(verdicts.map(|v| PlumbBob(v, size, None))),
					)
			}),
		))
}

fn lean_ladder() -> Element {
	View().class("flex-row flex-wrap items-end gap-4").children(
		[0.0, 0.45, 0.9, 0.95, 1.0, 1.2].map(|utilisation| {
			let lean = Lean::from_utilisation(utilisation);
			let verdict = status_of(utilisation);
			View()
				.class("items-center gap-1")
				.child(PlumbBob(verdict, 64, Some(lean)))
				.child(caption(&format!("u {utilisation} · {:.0}°", lean.angle)))
		}),
	)
}

fn controls_section(pill: RwSignal<String>) -> Element {
	let options = vec![
		PillOption::new("wind", "Wind").marked(true),
		PillOption::new("prop", "Propellant"),
		PillOption::new("engines", "Engines"),
	];
	let selected = pill.get();
	let chosen = selected.clone();
	View()
		.class("gap-6")
		.child(
			View()
				.class("flex-row flex-wrap gap-3")
				.child(ActionButton(
					"Save this break to the case".into(),
					ButtonKind::Primary,
					true,
					|| {},
				))
				.child(ActionButton(
					"Reset".into(),
					ButtonKind::Secondary,
					true,
					|| {},
				))
				.child(ActionButton(
					"Keep for later".into(),
					ButtonKind::Quiet,
					true,
					|| {},
				))
				.child(ActionButton(
					"Check 0 claims".into(),
					ButtonKind::Primary,
					false,
					|| {},
				)),
		)
		.child(
			View()
				.class("flex-row flex-wrap gap-x-2")
				.child(Pill("Reported".into(), true, || {}))
				.child(Pill("Limit".into(), false, || {}))
				.child(Pill("Breaks here".into(), false, || {})),
		)
		.child(specimen(
			"A pill group. The bullet marks a dial that has been moved.",
			PillGroup("Dials".into(), options, selected, move |id| {
				pill.set(id.to_owned())
			}),
		))
		.child(caption(&format!("Selected: {chosen}")))
		.child(
			View()
				.class("gap-3")
				.child(Divider(0))
				.child(caption("Inset 56 px, as between claim rows"))
				.child(Divider(56))
				.child(
					View()
						.class("gap-2")
						.child(Skeleton(60, 24))
						.child(Skeleton(85, 16)),
				),
		)
		.child(
			View()
				.class("flex-row flex-wrap gap-3 items-center")
				.children(
					[
						Glyph::Back,
						Glyph::Close,
						Glyph::Go,
						Glyph::Plus,
						Glyph::Minus,
						Glyph::Chevron,
						Glyph::Check,
						Glyph::Share,
					]
					.map(|glyph| Icon(glyph, 24, Tone::Ink)),
				),
		)
}

fn chips() -> Element {
	View()
		.class("flex-row flex-wrap gap-2")
		.children(verdict::ALL.map(VerdictChip))
}

fn dials(
	thrust: RwSignal<DialState>,
	wind: RwSignal<DialState>,
	engines: RwSignal<DialState>,
	real: RwSignal<DialState>,
) -> Element {
	let frame = || card().class("w-full max-w-[420px]");
	View()
		.class("flex-row flex-wrap gap-4")
		.child(specimen(
			"Possible zones are 20 px tall, beyond 10 px. The reported tick stays put. Presets: Reported, Limit, Breaks here.",
			frame().child(Dial(thrust, "dial-thrust".into())),
		))
		.child(specimen(
			"A dial in another unit: the engine stores m/s and the dial shows km/h.",
			frame().child(Dial(wind, "dial-wind".into())),
		))
		.child(specimen(
			"A count moves one whole engine at a time.",
			frame().child(Dial(engines, "dial-engines".into())),
		))
		.child(specimen(
			"An engine input as it is: hover time. The hard range is 0 to 120 s and the plausible range is 2 to 20 s, so most of the track is beyond.",
			frame().child(Dial(real, "dial-hover".into())),
		))
}

fn readouts(thrust: RwSignal<DialState>) -> Element {
	let holds = Lean::resting(Verdict::Holds);
	let breaks = Lean::resting(Verdict::Breaks);
	let cant = Lean::resting(Verdict::CantTell);
	let strained = Lean::from_utilisation(0.95);
	let at = ReadoutModel::pushing(
		Goal::Break,
		ReadoutState::AtReported,
		Verdict::Holds,
		Lean::from_utilisation(0.65),
		"1.55",
		"thrust ÷ weight",
		"It only breaks if the engines made 35% less thrust than reported, beyond the measured range.",
	);
	let pushed = ReadoutModel::pushing(
		Goal::Break,
		ReadoutState::Pushed,
		Verdict::Strained,
		strained,
		"1.05",
		"thrust ÷ weight",
		"Still strained. It only breaks if the crosswind was 20 km/h stronger than reported. That is still possible, so the uncertainty is real.",
	);
	let inside = ReadoutModel::flipped_inside(
		Goal::Break,
		Verdict::Breaks,
		breaks,
		"−0.4 m",
		"catch margin",
		"The crosswind was 20 km/h stronger than reported",
		"the tower's wind log for the minute of the catch",
	);
	let past = ReadoutModel::flipped_past_edge(
		Goal::Break,
		Verdict::Breaks,
		breaks,
		"0.94",
		"thrust ÷ weight",
		"Thrust per engine is beyond the measured range",
	);
	let save = ReadoutModel::pushing(
		Goal::Save,
		ReadoutState::AtReported,
		Verdict::Breaks,
		breaks,
		"−38 km",
		"lowest point of the path",
		"It only holds if the ship was going 40 m/s faster than tracked, beyond what the ship could reach.",
	);
	let saved = ReadoutModel::flipped_inside(
		Goal::Save,
		Verdict::Holds,
		holds,
		"+212 m/s",
		"speed to spare",
		"The ship was going 40 m/s faster than tracked",
		"independent radar tracking of the ship at release",
	);
	let none = ReadoutModel::pushing(
		Goal::Break,
		ReadoutState::AtReported,
		Verdict::CantTell,
		cant,
		"—",
		"no physics to push",
		"There is no physics to push here. A ship can break up on re-entry; the question is whether this one did.",
	);
	let live = live_readout(&thrust.get());
	let reset = move || {
		thrust.update(|dial| {
			dial.reset();
		});
	};
	let item = |label: &str, model: ReadoutModel| {
		specimen(
			label,
			card()
				.class("w-full max-w-[420px] p-4")
				.child(Readout(model, || {}, || {})),
		)
	};
	View()
		.class("flex-row flex-wrap gap-4")
		.child(item("At reported values", at))
		.child(item("Pushed, not flipped", pushed))
		.child(item("Flipped inside what's possible", inside))
		.child(item("Flipped only past the edge", past))
		.child(item("A claim that breaks: try to save it", save))
		.child(item("…and saved inside what's possible", saved))
		.child(item("Can't tell: no dials", none))
		.child(specimen(
			"Live: this readout follows the thrust dial above",
			card()
				.class("w-full max-w-[420px] p-4")
				.child(Readout(live, || {}, reset)),
		))
}

fn claim_rows() -> Element {
	let all = claims();
	let mut list = card().class("w-full max-w-[460px]");
	for (index, model) in all.iter().cloned().enumerate() {
		if index > 0 {
			list = list.child(Divider(56));
		}
		list = list.child(ClaimRow(model, || {}));
	}
	let pressed = card()
		.class("w-full max-w-[460px]")
		.child(ClaimRow(all[1].clone(), || {}).class(color::SURFACE_2.bg));
	let loading = card()
		.class("w-full max-w-[460px]")
		.child(ClaimRowLoading(2))
		.child(Divider(56))
		.child(ClaimRowSkeleton(70))
		.child(Divider(56))
		.child(ClaimRowSkeleton(60));
	View()
		.class("flex-row flex-wrap gap-4")
		.child(specimen("Rest: one row for each verdict", list))
		.child(
			View()
				.class("gap-4")
				.child(specimen("Pressed: the row turns surface-2", pressed))
				.child(specimen(
					"Loading: a small can't-tell bob and skeleton bars, never a spinner",
					loading,
				)),
		)
}

/// A stand-in for the globe behind floating surfaces: near-black, as space is.
fn stage(height: u32) -> Element {
	View().class(classes(&[
		&format!("relative w-full max-w-[420px] h-[{height}px] overflow-hidden"),
		Radius::Lg.class(),
		color::SLATE.bg,
	]))
}

fn claim_surface(
	thrust: RwSignal<DialState>,
	picker: RwSignal<String>,
	wind: RwSignal<DialState>,
	engines: RwSignal<DialState>,
	omnibox: Element,
) -> SurfaceContent {
	let dial = thrust.get();
	let live = live_readout(&dial);
	let chosen = picker.get();
	let options = vec![
		PillOption::new("thrust", "Thrust").marked(dial.is_moved()),
		PillOption::new("wind", "Wind").marked(wind.get().is_moved()),
		PillOption::new("engines", "Engines").marked(engines.get().is_moved()),
	];
	let (active, id) = match chosen.as_str() {
		"wind" => (wind, "claim-dial-wind"),
		"engines" => (engines, "claim-dial-engines"),
		_ => (thrust, "claim-dial-thrust"),
	};
	let goal = Goal::Break;
	let head = View()
		.class("gap-2")
		.child(text(
			"33 engines lifted the full stack off the pad",
			Step::Base,
			Weight::Semibold,
			Tone::Ink,
		))
		.child(Readout(
			live,
			|| {},
			move || {
				thrust.update(|dial| {
					dial.reset();
				});
			},
		));
	let body = View()
		.child(
			View()
				.class("px-4 pt-2 gap-2")
				.child(
					View()
						.class("flex-row items-center gap-2")
						.child(text(goal.heading(), Step::Sm, Weight::Bold, Tone::Ink).class("flex-1"))
						.child(caption("illustrative numbers")),
				)
				.child(text(goal.instruction(), Step::Sm, Weight::Normal, Tone::Ink2))
				.child(DialLegend()),
		)
		.child(
			View()
				.class("px-4")
				.child(PillGroup("Dials".into(), options, chosen, move |id| picker.set(id.to_owned()))),
		)
		.child(Dial(active, id.into()))
		.child(
			View()
				.class("px-4 pt-4 pb-4 gap-1")
				.child(text("Where the difficulty is", Step::Sm, Weight::Bold, Tone::Ink))
				.child(text(
					"The hard part is thrust against weight. 33 engines have to out-push about 5,000 t of rocket and propellant before it moves at all.",
					Step::Sm,
					Weight::Normal,
					Tone::Ink,
				)),
		);
	SurfaceContent::new(body).omnibox(omnibox).head(head)
}

fn omniboxes(query: RwSignal<String>) -> Element {
	let typed = query.get();
	let on_change = move |action: OmniboxAction| {
		if let OmniboxAction::Change(text) = action {
			query.set(text);
		}
	};
	let floating =
		|mode: OmniboxMode, narrow: bool, on_action: Box<dyn Fn(OmniboxAction) + Send + Sync>| {
			stage(88)
				.class("p-3")
				.child(Omnibox(mode, true, narrow, "A".into(), on_action))
		};
	View()
		.class("flex-row flex-wrap gap-4")
		.child(specimen(
			"Input: type to swap the avatar for the go arrow",
			floating(
				OmniboxMode::Input {
					value: typed,
					offline: false,
				},
				true,
				Box::new(on_change),
			),
		))
		.child(specimen(
			"In a case: what you asked, not the title",
			floating(
				OmniboxMode::InCase {
					question: "orbitledger.example/starship-flight".into(),
				},
				true,
				Box::new(|_| {}),
			),
		))
		.child(specimen(
			"Elsewhere: the screen's title",
			floating(
				OmniboxMode::Elsewhere {
					title: "Clips".into(),
				},
				true,
				Box::new(|_| {}),
			),
		))
		.child(specimen(
			"Working: the query, and a way to stop",
			floating(
				OmniboxMode::Working {
					query: "https://orbitledger.example/starship-flight".into(),
				},
				true,
				Box::new(|_| {}),
			),
		))
		.child(specimen(
			"Offline: the field is disabled and says why",
			floating(
				OmniboxMode::Input {
					value: String::new(),
					offline: true,
				},
				true,
				Box::new(|_| {}),
			),
		))
}

/// The sheet in three detents over a stand-in globe.
fn sheets(
	peek: RwSignal<Detent>,
	half: RwSignal<Detent>,
	tall: RwSignal<Detent>,
	thrust: RwSignal<DialState>,
	picker: RwSignal<String>,
	wind: RwSignal<DialState>,
	engines: RwSignal<DialState>,
) -> Element {
	let phone = |detent: RwSignal<Detent>, content: SurfaceContent, height: u32| {
		stage(height).children(sheet(detent, content))
	};
	let cases = |_: ()| {
		let mut list = View();
		for (index, model) in claims().into_iter().enumerate() {
			if index > 0 {
				list = list.child(Divider(56));
			}
			list = list.child(ClaimRow(model, || {}));
		}
		list
	};
	let omni = |mode: OmniboxMode| Omnibox(mode, true, true, "A".into(), |_| {});
	let head = View()
		.class("gap-1")
		.child(text("Starship flight", Step::Xl, Weight::Bold, Tone::Ink))
		.child(text(
			"Liftoff, tower catch, cargo release, ship lost on re-entry · from 5 reports",
			Step::Sm,
			Weight::Normal,
			Tone::Ink2,
		));
	let case_content = SurfaceContent::new(cases(()))
		.omnibox(omni(OmniboxMode::InCase {
			question: "orbitledger.example/starship-flight".into(),
		}))
		.head(head);
	let peek_content = SurfaceContent::new(View().class("p-4").child(text(
		"Claims settle as each check finishes.",
		Step::Sm,
		Weight::Normal,
		Tone::Ink2,
	)))
	.omnibox(omni(OmniboxMode::Elsewhere {
		title: "Claim 1 of 5".into(),
	}))
	.head(text(
		"Starship flight",
		Step::Base,
		Weight::Semibold,
		Tone::Ink,
	));
	let claim_content = claim_surface(
		thrust,
		picker,
		wind,
		engines,
		omni(OmniboxMode::Elsewhere {
			title: "Claim 1 of 5".into(),
		}),
	);
	View()
		.class("flex-row flex-wrap gap-4")
		.child(specimen(
			"Peek (196 px). Tap the handle to move to half, then full.",
			phone(peek, peek_content, 520),
		))
		.child(specimen(
			"Half (54%), with an omnibox in a case",
			phone(half, case_content, 700),
		))
		.child(specimen(
			"Tall (64%): a claim, with the readout as the head",
			phone(tall, claim_content, 760),
		))
}

/// The panel for wide screens, shown from 760 px up.
fn panel(
	thrust: RwSignal<DialState>,
	picker: RwSignal<String>,
	wind: RwSignal<DialState>,
	engines: RwSignal<DialState>,
) -> Element {
	let omni = Omnibox(
		OmniboxMode::Elsewhere {
			title: "Claim 1 of 5".into(),
		},
		false,
		false,
		"A".into(),
		|_| {},
	);
	let content = claim_surface(thrust, picker, wind, engines, omni);
	View()
		.class("hidden min-[760px]:flex")
		.child(specimen(
			&format!("Panel: from {PANEL_FROM} px the sheet becomes a 440 px panel docked left, with the omnibox inside"),
			stage(780).class("max-w-[480px]").child(Panel(content, false)),
		))
}

/// Every component in every state.
#[component]
pub fn Gallery() -> Element {
	let matrix_focus = remember(|| None);
	let thrust = remember(|| {
		DialState::new(dial(&thrust_input()).spec().clone().with_flip(Some(Flip {
			value: 1.4e6,
			outcome: Verdict::Breaks,
		})))
	});
	let wind = remember(|| dial(&wind_input()));
	let engines = remember(|| dial(&engines_input()));
	let real = remember(|| dial(&engine_input()));
	let picker = remember(|| "thrust".to_owned());
	let pill = remember(|| "wind".to_owned());
	let query = remember(String::new);
	let peek = remember(|| Detent::Peek);
	let half = remember(|| Detent::Half);
	let tall = remember(|| Detent::Tall);

	let mode = Mode::current();
	let theme = PillGroup(
		"Appearance".into(),
		Mode::ALL
			.map(|mode| PillOption::new(mode.label(), mode.label()))
			.to_vec(),
		mode.label().to_owned(),
		|label| {
			Mode::ALL
				.into_iter()
				.find(|mode| mode.label() == label)
				.unwrap_or_default()
				.apply();
		},
	);

	let _ = PresetKind::Reported;
	// The paper ground goes on a View inside the scroll view: native paints a View's background
	// but not a scroll view's.
	ScrollView().class("flex-1").test_id("kit").child(
		View()
			.class(classes(&["w-full min-h-screen items-center", color::PAPER.bg]))
			.child(
			View()
				.class("w-full max-w-[1100px] px-4 py-6 gap-12")
				.child(
					View()
						.class("gap-3")
						.child(
							View()
								.class("flex-row items-center gap-3")
								.child(PlumbBob(Verdict::Holds, 40, None))
								.child(super::lettering::lettering("Plumb UI kit".into(), 32, color::INK)),
						)
						.child(text(
							"Every component in every state. Every number here is illustrative sample data, not a verified fact about any flight.",
							Step::Sm,
							Weight::Normal,
							Tone::Ink2,
						))
						.child(theme),
				)
				.child(section(
					"Colour",
					"Paper is the default. Night is a full second palette. Switch above: every component follows.",
					vec![swatches()],
				))
				.child(section(
					"Type, radius, spacing, motion",
					"Skribble lettering names and measures things. System type carries sentences and controls.",
					vec![type_scale(), radii_and_space(), motion_table()],
				))
				.child(section(
					"Plumb bob",
					"The same peg, string and weight at every size. The limit tick is one full measure and the dashed plumb bob records uncertainty.",
					vec![bobs(), specimen("Lean for a margin's utilisation, from the engine's own bands", lean_ladder())],
				))
				.child(section(
					"Chart",
					"Illustrative time margin in seconds.",
					vec![chart_example()],
				))
				.child(section(
					"Verdict chip",
					"28 px tall. A chip is never a button; the row around it is.",
					vec![chips()],
				))
				.child(section(
					"Buttons, pills, dividers, skeletons, icons",
					"Every control is at least 44 px. Pills look 36 px tall inside a 44 px target.",
					vec![controls_section(pill)],
				))
				.child(section(
					"Dial",
					"Tap a segment, step with − and +, or use a preset. Everything works by tap alone.",
					vec![dials(thrust, wind, engines, real)],
				))
				.child(section(
					"Readout",
					"The bob, the chip, the metric and one sentence, in each state.",
					vec![readouts(thrust)],
				))
				.child(section(
					"Claim row",
					"A pressable row at least 64 px tall. Dividers are 1 px boxes inset to the text.",
					vec![claim_rows()],
				))
				.child(section(
					"Evidence matrix",
					"Select a letter to read the explanation. Rows with the same marks set the evidence aside visually.",
					vec![MatrixSpecimen(matrix_focus)],
				))
				.child(section(
					"Omnibox",
					"A 56 px floating box over the globe, bordered in rim.",
					vec![omniboxes(query)],
				))
				.child(section(
					"Sheet and panel",
					"One content API. The sheet floats on phones and changes detent when you tap its handle; the panel takes over from 760 px.",
					vec![
						sheets(peek, half, tall, thrust, picker, wind, engines),
						panel(thrust, picker, wind, engines),
					],
				)),
			),
	)
}

#[cfg(test)]
mod tests {
	use leptoskit_testing::Finder;
	use leptoskit_testing::WidgetTester;

	use super::*;

	/// Rendering panics on any class native cannot draw, so building the whole gallery at both
	/// widths in both modes proves every component sticks to the supported subset.
	#[test]
	fn the_gallery_renders_at_phone_and_desktop_width_in_both_modes() {
		let _owner = crate::ui::testing::owner();
		for mode in Mode::ALL {
			mode.apply();
			for (width, height) in [(390.0, 844.0), (1440.0, 900.0)] {
				let tester = WidgetTester::new(Gallery, width, height)
					.unwrap_or_else(|error| panic!("{mode:?} at {width}: {error}"));
				tester
					.find(&Finder::label("Plumb UI kit"))
					.expect("the title");
			}
		}
		Mode::Paper.apply();
	}

	#[test]
	fn the_gallery_shows_every_verdict_word_and_dial() {
		let _owner = crate::ui::testing::owner();
		// Tall, so nothing is scrolled out of the viewport.
		let tester = WidgetTester::new(Gallery, 390.0, 20000.0).expect("lays out");
		for word in ["Holds", "Strained", "Breaks", "Can't tell"] {
			assert!(!tester.find_all(&Finder::label(word)).is_empty(), "{word}");
		}
		for id in ["dial-thrust", "dial-wind", "dial-engines", "dial-hover"] {
			tester
				.find(&Finder::test_id(id))
				.unwrap_or_else(|e| panic!("{id}: {e}"));
		}
	}
}

#[component]
fn MatrixSpecimen(focus: RwSignal<Option<usize>>) -> Element {
	use plumb_shared::case::Evidence;
	use plumb_shared::case::Fit;
	use plumb_shared::case::Hypothesis;

	let descriptions = [
		("ferry", "Ferry signal", "The sound came from the ferry."),
		(
			"shore",
			"Shore signal",
			"Someone on the quay made the sound.",
		),
	];
	let explanations = descriptions
		.into_iter()
		.map(|(id, title, description)| {
			Hypothesis {
				id: id.into(),
				title: title.into(),
				description: description.into(),
			}
		})
		.collect();
	let row = |text: &str, ferry: Fit, shore: Fit| {
		super::evidence_matrix::EvidenceRow {
			observation: Evidence {
				text: text.into(),
				source_ids: Vec::new(),
				fits: [("ferry".into(), ferry), ("shore".into(), shore)].into(),
			},
			sources: "Field notes".into(),
		}
	};
	super::evidence_matrix::EvidenceMatrix(
		explanations,
		vec![
			row(
				"The ferry sounded its horn on camera.",
				Fit::Fits,
				Fit::DoesNotFit,
			),
			row(
				"A flash preceded the sound.",
				Fit::SaysNothing,
				Fit::SaysNothing,
			),
		],
		focus,
	)
}
