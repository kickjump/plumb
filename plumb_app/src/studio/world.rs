use std::time::Duration;

use leptos::leptos_dom::helpers::set_interval;
use leptos::leptos_dom::helpers::window_event_listener;
use leptos::prelude::*;
use plumb_shared::investigation::Kind;
use plumb_shared::investigation::Verdict;

use super::Desk;
use super::Sheet;
use super::icon;
use super::kind_name;
use super::library;
use super::measure;
use super::number;

#[derive(Clone, Copy)]
pub(super) struct Player {
	pub playing: RwSignal<bool>,
	progress: RwSignal<f64>,
	speed: RwSignal<f64>,
	reset: RwSignal<u32>,
	zoom: RwSignal<i32>,
}

impl Player {
	pub fn new() -> Self {
		Self {
			playing: RwSignal::new(false),
			progress: RwSignal::new(0.42),
			speed: RwSignal::new(1.),
			reset: RwSignal::new(0),
			zoom: RwSignal::new(0),
		}
	}

	fn toggle(self) {
		if self.progress.get_untracked() >= 1. {
			self.progress.set(0.);
		}
		self.playing.update(|playing| *playing = !*playing);
	}

	pub fn restart(self) {
		self.playing.set(false);
		self.progress.set(0.42);
		self.reset.update(|reset| *reset += 1);
	}
}

pub(super) fn bind_playback(desk: Desk) {
	let player = desk.player;
	Effect::new(move |_| {
		if player.playing.get() {
			// One full traversal takes 18 seconds at 1×. Never advance a paused view.
			let timer = set_interval(
				move || {
					let next =
						player.progress.get_untracked() + player.speed.get_untracked() / 540.;
					player.progress.set(next.min(1.));
					if next >= 1. {
						player.playing.set(false);
					}
				},
				Duration::from_millis(33),
			);
			match timer {
				Ok(timer) => on_cleanup(move || timer.clear()),
				Err(_) => {
					player.playing.set(false);
					desk.notice
						.set("Playback unavailable. Drag the timeline to explore.".into());
				}
			}
		}
	});
	Effect::new(move |_| {
		let listener = window_event_listener(leptos::ev::keydown, move |event| {
			if desk.sheet.get_untracked().is_some()
				|| event.default_prevented()
				|| event.repeat()
				|| event.is_composing()
				|| event.alt_key()
			{
				return;
			}
			let focus = document().active_element();
			if focus.as_ref().is_some_and(|el| {
				match el.tag_name().as_str() {
					"INPUT" => el.get_attribute("type").as_deref() != Some("range"),
					"TEXTAREA" | "SELECT" => true,
					_ => el.has_attribute("contenteditable"),
				}
			}) {
				return;
			}
			let key = event.key();
			if (event.ctrl_key() || event.meta_key()) && key == "s" && !event.shift_key() {
				event.prevent_default();
				library::save(desk, false);
				return;
			}
			if event.ctrl_key()
				|| event.meta_key()
				|| (event.shift_key() && !matches!(key.as_str(), "L" | "R"))
			{
				return;
			}
			match key.as_str() {
				// Preserve native Space activation without disabling other shortcuts
				// when a clicked button retains focus.
				" " if focus.is_none_or(|el| el.tag_name() == "BODY") => player.toggle(),
				"r" | "R" => player.reset.update(|v| *v += 1),
				"l" | "L" => desk.show(Sheet::Library),
				value => {
					if let Ok(index) = value.parse::<usize>()
						&& index > 0
						&& index <= desk.case.with_untracked(|case| case.scenarios.len())
					{
						desk.selected.set(index - 1);
					} else {
						return;
					}
				}
			}
			event.prevent_default();
		});
		on_cleanup(move || listener.remove());
	});
}

pub(super) fn world(desk: Desk) -> impl IntoView {
	let player = desk.player;
	// Keep both sides of a two-scenario comparison above the fold. Announce
	// changes to the summary only, even as the observation slider moves.
	let selection = Memo::new(move |_| {
		let index = desk.selected.get();
		desk.case.with(|case| {
			desk.report.with(|report| {
				let summary =
					|i: usize| (case.scenarios[i].name.clone(), report.findings[i].verdict);
				let other = (case.scenarios.len() == 2).then(|| summary(1 - index));
				(
					summary(index),
					other,
					case.observed != desk.observation.get().baseline,
				)
			})
		})
	});
	let elapsed = move || {
		desk.case.with(|case| {
			let progress = player.progress.get();
			if case.kind == Kind::Horizon {
				format!(
					"{} km",
					number(desk.report.with(|r| r.distance_km) * progress)
				)
			} else {
				measure(case.kind, case.observed * progress)
			}
		})
	};
	let duration = move || {
		desk.case.with(|case| {
			if case.kind == Kind::Horizon {
				format!("{} km", number(desk.report.with(|r| r.distance_km)))
			} else {
				measure(case.kind, case.observed)
			}
		})
	};
	view! {
		<section class="world" aria-label="3D reconstruction">
			<div class="space">
				<div class="masthead">
					<div class="case-line">
						<div class="kicker">
							{move || desk.case.with(|case| icon(match case.kind {
								Kind::Journey => "plane", Kind::Sound => "sound", Kind::Horizon => "sight",
							}))}
							{move || desk.case.with(|case| kind_name(case.kind))}<span>"investigation"</span>
						</div>
						{move || {
							let (selected, other, testing) = selection.get();
							let result = |(name, verdict), active: bool| {
								let (tone, label) = match verdict {
									Verdict::Fits => ("fits", "Fits"),
									Verdict::Borderline => ("borderline", "Borderline"),
									Verdict::Conflicts => ("conflicts", "Conflicts"),
								};
								view! {
									<output class="selection" aria-label=if active {"Selected scenario"} else {"Other scenario"}>
										<span>{if active {format!("Showing {name}")} else {name}}</span>
										<strong class=tone>{label}</strong>
									</output>
								}
							};
							view! {
								{testing.then(|| view! { <span class="what-if">"What if"</span> })}
								{result(selected, true)}
								{other.map(|pair| result(pair, false))}
							}
						}}
					</div>
					<h1 class:long=move || desk.case.with(|case| case.title.chars().count() > 45)>
						<button title="Choose a case" aria-haspopup="dialog" on:click=move |_| desk.show(Sheet::Library)>
							<span>{move || desk.case.with(|case| case.title.clone())}</span>{icon("down")}
						</button>
					</h1>
				</div>
				<div class="orbit-frame">
					<plumb-orbit
						case-json=move || desk.case.with(|case| serde_json::to_string(case).expect("valid case"))
						report-json=move || desk.report.with(|report| serde_json::to_string(report).expect("valid report"))
						scenario=move || desk.selected.get().to_string()
						progress=move || player.progress.get().to_string()
						reset=move || player.reset.get().to_string()
						zoom=move || player.zoom.get().to_string()
					></plumb-orbit>
				</div>
				<div class="map-info">
					<div class="distance">
						<em>{move || desk.report.with(|r| number(r.distance_km))} " km"</em>
						<span>{move || desk.case.with(|case| match case.kind {
							Kind::Journey => "Shortest route",
							Kind::Sound | Kind::Horizon => "Sphere model",
						})}</span>
					</div>
					<span class="gesture">{icon("rotate")}"Drag to rotate"</span>
					<div class="camera">
						<button title="Zoom out" aria-label="Zoom out" on:click=move |_| player.zoom.update(|v| *v -= 1)>{icon("minus")}</button>
						<button title="Zoom in" aria-label="Zoom in" on:click=move |_| player.zoom.update(|v| *v += 1)>{icon("plus")}</button>
						<button title="Recenter (R)" aria-label="Recenter" on:click=move |_| player.reset.update(|v| *v += 1)>{icon("focus")}</button>
					</div>
				</div>
			</div>
			<div class="transport">
				<button class="play" title="Play or pause (Space)" aria-label=move || if player.playing.get() {"Pause"} else {"Play"}
					on:click=move |_| player.toggle()>{move || icon(if player.playing.get() {"pause"} else {"play"})}</button>
				<div class="track">
					<div class="track-label"><span>{elapsed}</span><span>{duration}</span></div>
					<input type="range" aria-label="Replay position" min="0" max="1" step="0.001"
						aria-valuetext=elapsed value=move || player.progress.get() prop:value=move || player.progress.get()
						style=move || format!("--fill:{}%", player.progress.get()*100.)
						on:input=move |event| {
							if let Ok(progress) = event_target_value(&event).parse() {
								player.playing.set(false);
								player.progress.set(progress);
							}
						}/>
				</div>
				<button class="speed" title="Change replay speed"
					aria-label=move || format!("{}× · Change replay speed", player.speed.get())
					on:click=move |_| player.speed.update(|s| *s = if *s >= 4. {0.5} else {*s * 2.})>
					{move || format!("{}×", player.speed.get())}
				</button>
			</div>
		</section>
	}
}
