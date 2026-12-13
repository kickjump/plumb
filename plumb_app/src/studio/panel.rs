use leptos::prelude::*;
use plumb_shared::investigation::Finding;
use plumb_shared::investigation::Investigation;
use plumb_shared::investigation::Kind;
use plumb_shared::investigation::Report;
use plumb_shared::investigation::Stance;
use plumb_shared::investigation::Verdict;
use plumb_shared::investigation::evaluate;

use super::Desk;
use super::Observation;
use super::Sheet;
use super::Tab;
use super::icon;
use super::measure;
use super::number;
use super::quantity;
use super::units;

pub(super) fn panel(desk: Desk) -> impl IntoView {
	let tab = move |page, title| {
		view! {
			<button aria-pressed=move || (desk.tab.get() == page).to_string() on:click=move |_| desk.tab.set(page)>
				{title}
				{(page == Tab::Evidence).then(|| view! {<small>{move || desk.case.with(|c| c.evidence.len())}</small>})}
			</button>
		}
	};
	view! {
		<aside class="inspector" aria-label="Investigation">
			<div class="question">
				<div class="line">
					<span class="kicker">"The question"</span>
					<button class="inline" title="Edit case" aria-label="Edit case" on:click=move |_| desk.show(Sheet::Edit)>
						{icon("edit")}"Edit case"
					</button>
				</div>
				<h2>{move || desk.case.with(|c| c.question.clone())}</h2>
			</div>
			<nav class="tabs" aria-label="Investigation views">
				{tab(Tab::Scenarios, "Scenarios")}
				{tab(Tab::Evidence, "Evidence")}
				{tab(Tab::Method, "Method")}
			</nav>
			<div class="panel-body">
				{move || match desk.tab.get() {
					Tab::Scenarios => scenarios(desk).into_any(),
					Tab::Evidence => evidence(desk).into_any(),
					Tab::Method => method(desk).into_any(),
				}}
			</div>
		</aside>
	}
}

// Keep fractional inputs distinguishable even when the clock rounds to a second.
fn reading(kind: Kind, value: f64) -> String {
	if value.fract() == 0. {
		measure(kind, value)
	} else if kind == Kind::Horizon {
		format!("{value} m")
	} else {
		format!("{value} s")
	}
}

fn observation(desk: Desk, slider: NodeRef<leptos::html::Input>) -> impl IntoView {
	let amount = move || desk.case.with(|c| c.observed);
	// Announce the baseline once when leaving it, not on every slider tick.
	let original = Memo::new(move |_| {
		desk.case.with(|case| {
			let baseline = desk.observation.get().baseline;
			(case.observed != baseline).then(|| reading(case.kind, baseline))
		})
	});
	let label = move || {
		desk.case.with(|c| {
			match c.kind {
				Kind::Journey => "Crossing time",
				Kind::Sound => "Sound delay",
				Kind::Horizon => "Observer height",
			}
		})
	};
	let current = move || desk.case.with(|c| reading(c.kind, c.observed));
	view! {
		<div class="observation">
			<div class="line">
				<label for="measured">{label}</label>
				<output for="measured">{current}</output>
			</div>
			<input node_ref=slider id="measured" type="range" min=move || desk.observation.get().min max=move || desk.observation.get().max
				step="any" value=amount prop:value=amount aria-valuetext=current aria-describedby="original-reading"
				style=move || {
					let Observation { min, max, .. } = desk.observation.get();
					format!("--fill:{}%", 100. * (amount()-min)/(max-min))
				}
				on:input=move |event| {
					let input = event_target::<web_sys::HtmlInputElement>(&event);
					let Observation { min, max, precision, .. } = desk.observation.get_untracked();
					desk.change_time(((input.value_as_number()*precision).round()/precision).clamp(min,max));
					// A horizon edit can be rejected when no finite target would be visible.
					input.set_value_as_number(desk.case.with_untracked(|c| c.observed));
				}/>
			<div id="original-reading" role="status">
				{move || original.get().map(|value| view! {
					<strong>"What if"</strong> {format!(" Original {value}")}
				})}
			</div>
			<div class="line minor">
				<button class="inline" on:click=move |_| desk.show(Sheet::Edit)>
					{move || desk.case.with(|c| format!("± {} {}", c.tolerance, if c.kind==Kind::Horizon {"m"} else {"s"}))}
					{move || desk.case.with(|c| if c.kind != Kind::Horizon && c.tolerance > 0. {
						" tolerance window "
					} else {
						" tolerance "
					})} {icon("edit")}
				</button>
				<button class="inline" title="Restore the original observation" on:click=move |_| {
					desk.change_time(desk.observation.get_untracked().baseline);
				}>{icon("reset")} "Reset"</button>
			</div>
		</div>
	}
}

pub(super) fn fitting_time(
	case: &Investigation,
	index: usize,
	finding: &Finding,
	slider: Observation,
) -> Option<f64> {
	if case.kind == Kind::Horizon || finding.verdict != Verdict::Conflicts {
		return None;
	}
	// Round inward so the entire tolerance window stays within the prediction.
	let low = (finding.predicted_low + case.tolerance).max(slider.min);
	let high = (finding.predicted_high - case.tolerance).min(slider.max);
	let first = (low * slider.precision).ceil();
	let last = (high * slider.precision).floor();
	if first > last {
		return None;
	}
	let mut trial = case.clone();
	trial.observed = (case.observed * slider.precision).clamp(first, last) / slider.precision;
	let report = evaluate(&trial).ok()?;
	(report.findings[index].verdict == Verdict::Fits).then_some(trial.observed)
}

/// One linear axis for the entire plot. Time is measured in seconds, reach in km.
/// The observer's height uncertainty is already in the modelled reach intervals.
struct Comparison {
	start: f64,
	end: f64,
	marker: f64,
	window: (f64, f64),
}

impl Comparison {
	fn new(case: &Investigation, report: &Report) -> Self {
		let (marker, tolerance) = if case.kind == Kind::Horizon {
			(report.distance_km, 0.)
		} else {
			(case.observed, case.tolerance)
		};
		let window = ((marker - tolerance).max(0.), marker + tolerance);
		let (mut start, mut end) = window;
		for finding in &report.findings {
			start = start.min(finding.predicted_low);
			end = end.max(finding.predicted_high);
		}
		if start == end {
			// A single point has no span. Give it a scale without widening the interval.
			start = 0.;
			end = (end * 2.).max(1.);
		}
		Self {
			start,
			end,
			marker,
			window,
		}
	}

	fn position(&self, value: f64) -> f64 {
		(value - self.start) / (self.end - self.start) * 100.
	}

	fn interval(&self, low: f64, high: f64) -> String {
		format!(
			"left:{}%;right:{}%",
			self.position(low),
			100. - self.position(high)
		)
	}
}

// The ordinary clock rounds to seconds. Extremely slow
// journeys need more compact labels. Keep nearly coincident endpoints
// distinct as well, even if the difference is smaller than a screen pixel.
fn labels(kind: Kind, low: f64, high: f64) -> (String, String) {
	let unit = if kind == Kind::Horizon { "km" } else { "s" };
	let label = |value: f64| {
		if kind == Kind::Horizon {
			format!("{} km", number(value))
		} else if value >= 3_600_000. {
			format!("{value:.3e} s")
		} else {
			measure(kind, value)
		}
	};
	let pair = (label(low), label(high));
	if low != high && pair.0 == pair.1 {
		(format!("{low:e} {unit}"), format!("{high:e} {unit}"))
	} else {
		pair
	}
}

fn verdict(verdict: Verdict) -> impl IntoView {
	let (tone, glyph, label) = match verdict {
		Verdict::Fits => ("fits", "check", "Fits"),
		Verdict::Borderline => ("borderline", "warn", "Borderline"),
		Verdict::Conflicts => ("conflicts", "x", "Conflicts"),
	};
	view! {<em class=tone>{icon(glyph)}{label}</em>}
}

fn comparison(desk: Desk) -> impl IntoView {
	move || {
		let case = desk.case.get();
		let report = desk.report.get();
		let chart = Comparison::new(&case, &report);
		let (start, end) = labels(case.kind, chart.start, chart.end);
		let reference = if case.kind == Kind::Horizon {
			format!("{} km apart", number(chart.marker))
		} else if case.observed != desk.observation.get().baseline {
			"Test time".to_owned()
		} else {
			"Observed time".to_owned()
		};
		let marker = format!("left:{}%", chart.position(chart.marker));
		let window = chart.interval(chart.window.0, chart.window.1);
		view! {
			<div class="alternatives">
				<div class="axis">
					<span class="reference">{reference}</span>
					<span class="limits"><span>{start}</span><span>{end}</span></span>
				</div>
				<div class="plot">
					{case.scenarios.into_iter().zip(report.findings).enumerate().map(|(index,(scenario, finding))| {
						let (low, high) = (finding.predicted_low, finding.predicted_high);
						let (from, to) = labels(case.kind, low, high);
						let range = if low == high { from } else { format!("{from} – {to}") };
						view! {
							<button class="alternative" aria-pressed=move || (desk.selected.get()==index).to_string()
								on:click=move |_| desk.selected.set(index)>
								<span class="legend"><b>{scenario.name}</b>{verdict(finding.verdict)}</span>
								<span class="prediction">
									<span class="gauge" aria-hidden="true"><i style=chart.interval(low,high)></i></span>
									<small>{range}</small>
								</span>
							</button>
						}
					}).collect_view()}
					<div class="overlay" aria-hidden="true">
						<span class="window" style=window></span>
						<span class="plumb" style=marker>
							<svg viewBox="0 0 16 20" fill="currentColor">
								<path d="M6 0h4v3l4 4-6 12L2 7l4-4z"/>
								<path d="M5 7h6m-3 1v6" fill="none" stroke="var(--paper)"/>
							</svg>
						</span>
					</div>
				</div>
			</div>
		}
	}
}

fn scenarios(desk: Desk) -> impl IntoView {
	let slider = NodeRef::<leptos::html::Input>::new();
	view! {
		<section class="tests">
			{observation(desk, slider)}
			<div class="line section-head">
				<h3>{move || desk.case.with(|c| if c.kind==Kind::Horizon {"Predicted reach"} else {"Predicted time"})}</h3>
				<button class="inline" disabled=move || desk.case.with(|c| c.scenarios.len() >= 6)
					on:click=move |_| desk.show(Sheet::Scenario(None))>{icon("plus")}"Add scenario"</button>
			</div>
			{comparison(desk)}
			{move || {
				let index = desk.selected.get();
				desk.case.with(|case| {
					let time = desk.report.with(|report| {
						fitting_time(case, index, &report.findings[index], desk.observation.get())
					})?;
					let delta = measure(case.kind, (time - case.observed).abs());
					let direction = if time > case.observed {"longer"} else {"shorter"};
					let action = format!("Try {}", reading(case.kind, time));
					let label = format!("{action} to fit {}", case.scenarios[index].name);
					Some(view! {
						<div class="line trial">
							<span>{format!("{delta} {direction} to fit")}</span>
							<button aria-label=label on:click=move |_| {
								desk.change_time(time);
								if let Some(input) = slider.get_untracked() {
									let _ = input.focus();
								}
							}>{action}</button>
						</div>
					})
				})
			}}
			<div class="assumption">
				<div class="line">
					<h3>{move || desk.case.with(|case| case.scenarios[desk.selected.get()].name.clone())}</h3>
					<button class="inline" aria-label="Edit scenario" on:click=move |_| desk.show(Sheet::Scenario(Some(desk.selected.get_untracked())))>
						{icon("edit")}"Edit scenario"
					</button>
				</div>
				<p class="result" role="status">{move || desk.report.with(|r| r.findings[desk.selected.get()].explanation.clone())}</p>
				{move || {
					let case = desk.case.get();
					let index = desk.selected.get();
					let scenario = &case.scenarios[index];
					let needed = desk.report.with(|report| report.findings[index].threshold);
					let unit = units(case.kind);
					view! {
						<div class="bounds">
							<b>{quantity(case.kind)}</b>
							<div class="line"><span>"Assumed"</span><b>{format!("{}–{} {unit}", number(scenario.low), number(scenario.high))}</b></div>
							<div class="line"><span>"Required"</span><b>{format!("{} {unit}",number(needed))}</b></div>
						</div>
						<p>{scenario.assumption.clone()}</p>
					}
				}}
				<button class="inline" on:click=move |_| desk.tab.set(Tab::Method)>"How this works" {icon("out")}</button>
			</div>
		</section>
	}
}

fn evidence(desk: Desk) -> impl IntoView {
	let selected = move || {
		desk.case
			.with(|case| case.scenarios[desk.selected.get()].name.clone())
	};
	view! {
		<section class="evidence">
			<div class="line section-head">
				<h3>"Source groups"</h3>
				<button class="inline" disabled=move || desk.case.with(|c| c.evidence.len()>=32)
					on:click=move |_| desk.show(Sheet::Evidence(None))>{icon("plus")}"Add evidence"</button>
			</div>
			<p>"Sources with the same origin count once. Select a scenario to review its sources. Your judgments don’t change the physics."</p>
			<div class="tallies">
				{move || {
					let report = desk.report.get();
					desk.case.get().scenarios.into_iter().zip(report.findings).enumerate().map(|(i, (scenario, finding))| view! {
						<button aria-pressed=move || (desk.selected.get()==i).to_string() on:click=move |_| desk.selected.set(i)>
							<b>{scenario.name}</b>
							<small>{format!("{} support · {} challenge · {} mixed", finding.supports, finding.challenges, finding.mixed)}</small>
						</button>
					}).collect_view()
				}}
			</div>
			{move || desk.case.with(|c| c.evidence.is_empty()).then(|| view! {
				<p>"Add a record or field note to test each explanation."</p>
			})}
			<For each=move || desk.case.with(|case| 0..case.evidence.len()) key=|index| *index let(i)>
				<article>
					{move || {
						let evidence = desk.case.with(|case| case.evidence.get(i).cloned())?;
						let source = if evidence.url.is_empty() {
							view! {<b>{evidence.source}</b>}.into_any()
						} else {
							view! {<a href=evidence.url rel="noopener noreferrer" referrerpolicy="no-referrer" target="_blank">{evidence.source}{icon("out")}</a>}.into_any()
						};
						Some(view! {
							<div class="line">{source}
								<button aria-label="Edit evidence" title="Edit evidence" on:click=move |_| desk.show(Sheet::Evidence(Some(i)))>{icon("edit")}</button>
							</div>
							<small>{evidence.group}</small>
							<p>{evidence.note}</p>
						})
					}}
					<div class="stance" role="group" aria-label=move || format!("Stance on {}",selected())>
						{[Stance::Supports,Stance::Challenges,Stance::Neutral].into_iter().map(|stance| view! {
							<button aria-pressed=move || desk.case.with(|case| {
								case.evidence.get(i).is_some_and(|entry| entry.stances[desk.selected.get()] == stance).to_string()
							}) on:click=move |_| {
								desk.case.update(|case| case.evidence[i].stances[desk.selected.get_untracked()]=stance);
							}>
								{format!("{stance:?}")}
							</button>
						}).collect_view()}
					</div>
				</article>
			</For>
		</section>
	}
}

fn method(desk: Desk) -> impl IntoView {
	view! {
		<section class="method">
			<h3>"What the model tests"</h3>
			<p>{move || desk.case.with(|c| match c.kind {
				Kind::Journey => "Divide the shortest surface distance by each assumed average ground speed to get the crossing time.",
				Kind::Sound => "Divide the surface distance by each assumed effective sound speed to get the delay.",
				Kind::Horizon => "Add the observer’s and target’s horizon distances. The higher either one is, the farther apart they can be and still see each other.",
			})}</p>
			<p>{move || desk.report.with(|r| r.caveat.clone())}</p>
			<h3>"Reading the result"</h3>
			{move || {
				let (key, fits, borderline, conflicts) = if desk.case.with(|c| c.kind==Kind::Horizon) {
					("The plumb line marks the distance between the two places. Each bar spans the possible reach, including the observer’s height tolerance.",
					"Even the shortest reach covers the distance.", "Only some pairs of heights work.", "Even the longest reach falls short.")
				} else {
					("Each bar spans the predicted times. The plumb line marks the time on the slider. Shading shows the tolerance window, which may be too narrow to see. Clocks show hours, minutes and seconds.",
					"The prediction covers the whole tolerance window.", "The prediction covers part of the window.", "The prediction misses the window.")
				};
				view! {
					<p>{key}</p>
					<dl>
						<dt>{verdict(Verdict::Fits)}</dt><dd>{fits}</dd>
						<dt>{verdict(Verdict::Borderline)}</dt><dd>{borderline}</dd>
						<dt>{verdict(Verdict::Conflicts)}</dt><dd>{conflicts}</dd>
					</dl>
				}
			}}
			<p>"A fit shows physical possibility under the assumptions. It cannot establish what happened. Replay illustrates progress along the modelled path."</p>
			<h3>"Next test"</h3>
			<b>{move || desk.case.with(|case| case.scenarios[desk.selected.get()].name.clone())}</b>
			<p>{move || desk.report.with(|r| r.findings[desk.selected.get()].next_test.clone())}</p>
			<h3>"Keyboard"</h3>
			<p>"Use arrow keys on sliders. Outside controls, press Space to play or pause, 1–6 to switch scenarios, R to recenter, or L for the library."</p>
		</section>
	}
}

#[cfg(test)]
mod tests {
	use plumb_shared::investigation::examples;

	use super::*;

	#[test]
	fn every_interval_shares_the_observation_axis() {
		for case in examples() {
			let report = evaluate(&case).unwrap();
			let chart = Comparison::new(&case, &report);
			assert_eq!(chart.position(chart.start), 0.);
			assert_eq!(chart.position(chart.end), 100.);
			assert!((0. ..=100.).contains(&chart.position(chart.marker)));
			for finding in &report.findings {
				let left = chart.position(finding.predicted_low);
				let right = chart.position(finding.predicted_high);
				assert!(0. <= left && left <= right && right <= 100.);
			}
			if case.kind == Kind::Horizon {
				assert_eq!(chart.marker, report.distance_km);
				assert_eq!(chart.window, (report.distance_km, report.distance_km));
			} else {
				assert_eq!(chart.marker, case.observed);
				assert_eq!(
					chart.window,
					(
						case.observed - case.tolerance,
						case.observed + case.tolerance
					)
				);
			}
		}
	}

	#[test]
	fn coincident_points_and_extreme_speeds_keep_finite_positions_and_units() {
		let mut case = examples().remove(2);
		case.destination = case.origin.clone();
		case.observed = 0.;
		case.tolerance = 0.;
		case.scenarios.truncate(1);
		case.evidence.clear();
		case.scenarios[0].low = 0.;
		case.scenarios[0].high = 0.;
		let chart = Comparison::new(&case, &evaluate(&case).unwrap());
		assert_eq!(chart.position(chart.marker), 0.);
		assert_eq!(chart.interval(0., 0.), "left:0%;right:100%");

		let mut case = examples().remove(0);
		case.tolerance = 1e9;
		case.scenarios[0].low = 1e-9;
		case.scenarios[0].high = 1e9;
		case.origin.lat = 90.;
		case.destination.lat = -90.;
		let chart = Comparison::new(&case, &evaluate(&case).unwrap());
		assert_eq!(chart.window.0, 0.);
		assert!(chart.end > 1e16);
		assert!(chart.position(case.observed) > 0.);
		assert!(
			labels(case.kind, chart.start, chart.end)
				.1
				.ends_with("e16 s")
		);
		let (from, to) = labels(Kind::Sound, 61.1, 61.2);
		assert_ne!(from, to);
	}
}
