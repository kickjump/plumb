use leptos::prelude::*;
use plumb_shared::investigation::Evidence;
use plumb_shared::investigation::Investigation;
use plumb_shared::investigation::Kind;
use plumb_shared::investigation::Place;
use plumb_shared::investigation::Scenario;
use plumb_shared::investigation::Stance;
use plumb_shared::investigation::evaluate;
use web_sys::FormData;

use super::Desk;
use super::Observation;
use super::Sheet;
use super::confirm;
use super::icon;
use super::kind_name;
use super::quantity;
use super::units;

pub(super) fn form(desk: Desk, sheet: Sheet) -> impl IntoView {
	let case = desk.case.get_untracked();
	let kind = RwSignal::new(if sheet == Sheet::New {
		Kind::Journey
	} else {
		case.kind
	});
	let node = NodeRef::<leptos::html::Form>::new();
	let (fields, remove) = match sheet {
		Sheet::Edit | Sheet::New => {
			(
				case_fields(kind, (sheet == Sheet::Edit).then_some(&case)).into_any(),
				false,
			)
		}
		Sheet::Scenario(index) => {
			(
				scenario_fields(kind, index.map(|i| &case.scenarios[i])).into_any(),
				index.is_some() && case.scenarios.len() > 1,
			)
		}
		Sheet::Evidence(index) => {
			(
				evidence_fields(&case, index.map(|i| &case.evidence[i])).into_any(),
				index.is_some(),
			)
		}
		_ => unreachable!(),
	};
	let submit = move |event: leptos::ev::SubmitEvent| {
		event.prevent_default();
		let Some(data) = node
			.get()
			.and_then(|form| FormData::new_with_form(&form).ok())
		else {
			desk.notice.set("Could not read this form.".into());
			return;
		};
		let mut case = desk.case.get_untracked();
		let mut selected = desk.selected.get_untracked();
		let fields = Fields(data);
		match sheet {
			Sheet::Edit | Sheet::New => {
				case.title = fields.text("title");
				case.question = fields.text("question");
				case.kind = kind.get_untracked();
				case.origin = fields.place("from");
				case.destination = fields.place("to");
				if case.kind == Kind::Horizon {
					case.observed = fields.number("observed");
					case.tolerance = fields.number("tolerance");
				} else {
					let Some(time) = elapsed_seconds(&fields.text("observed")).filter(|t| *t > 0.)
					else {
						desk.notice
							.set("Enter a positive elapsed time in seconds or HH:MM:SS.".into());
						return;
					};
					let Some(tolerance) = elapsed_seconds(&fields.text("tolerance")) else {
						desk.notice.set(
							"Enter a tolerance of zero or more in seconds or HH:MM:SS.".into(),
						);
						return;
					};
					case.observed = time;
					case.tolerance = tolerance;
				}
				if sheet == Sheet::New {
					case.scenarios = vec![fields.scenario()];
					case.evidence.clear();
					desk.replace(case, None, true);
					return;
				}
				if let Err(error) = evaluate(&case) {
					desk.notice.set(error);
					return;
				}
				let baseline = desk.observation.get_untracked().baseline;
				desk.observation.set(Observation::new(&case, baseline));
				desk.player.restart();
			}
			Sheet::Scenario(index) => {
				selected = index.unwrap_or(case.scenarios.len());
				if let Some(i) = index {
					case.scenarios[i] = fields.scenario();
				} else {
					case.scenarios.push(fields.scenario());
					for evidence in &mut case.evidence {
						evidence.stances.push(Stance::Neutral);
					}
				}
			}
			Sheet::Evidence(index) => {
				let evidence = Evidence {
					source: fields.text("source"),
					url: fields.text("url"),
					note: fields.text("note"),
					group: fields.text("group"),
					stances: (0..case.scenarios.len())
						.map(|i| {
							match fields.text(&format!("stance-{i}")).as_str() {
								"Supports" => Stance::Supports,
								"Challenges" => Stance::Challenges,
								_ => Stance::Neutral,
							}
						})
						.collect(),
				};
				if let Some(i) = index {
					case.evidence[i] = evidence;
				} else {
					case.evidence.push(evidence);
				}
			}
			_ => unreachable!(),
		}
		desk.apply(case, selected);
	};
	let remove_item = move |_| {
		let mut case = desk.case.get_untracked();
		if !confirm("Remove this entry from the case?") {
			return;
		}
		match sheet {
			Sheet::Scenario(Some(i)) => {
				case.scenarios.remove(i);
				for source in &mut case.evidence {
					source.stances.remove(i);
				}
				desk.apply(case, 0);
			}
			Sheet::Evidence(Some(i)) => {
				case.evidence.remove(i);
				desk.apply(case, desk.selected.get_untracked());
			}
			_ => unreachable!(),
		}
	};
	view! {
		<form node_ref=node on:submit=submit class:new-case=sheet==Sheet::New>
			{fields}
			<div class="actions">
				{remove.then(|| view! {<button type="button" class="danger" on:click=remove_item>{icon("trash")}"Remove"</button>})}
				<button type="button" on:click=move |_| desk.close()>"Cancel"</button>
				<button type="submit" class="primary">{if sheet==Sheet::New {"Create case"} else {"Apply changes"}}</button>
			</div>
		</form>
	}
}

// Hours can exceed a day. Only the seconds field can have a fractional part.
fn elapsed_seconds(input: &str) -> Option<f64> {
	let Some((hours, rest)) = input.split_once(':') else {
		return input
			.parse::<f64>()
			.ok()
			.filter(|s| s.is_finite() && *s >= 0.);
	};
	let (minutes, seconds) = rest.split_once(':')?;
	let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
	let whole = match seconds.split_once('.') {
		Some((whole, fraction)) if digits(fraction) => whole,
		Some(_) => return None,
		None => seconds,
	};
	if !digits(hours)
		|| minutes.len() != 2
		|| !digits(minutes)
		|| whole.len() != 2
		|| !digits(whole)
	{
		return None;
	}
	let h = hours.parse::<u32>().ok()?;
	let m = minutes.parse::<u8>().ok()?;
	let s = seconds.parse::<f64>().ok()?;
	(m < 60 && s < 60.).then_some(f64::from(h) * 3600. + f64::from(m) * 60. + s)
}

struct Fields(FormData);

impl Fields {
	fn text(&self, key: &str) -> String {
		self.0
			.get(key)
			.as_string()
			.unwrap_or_default()
			.trim()
			.into()
	}

	fn number(&self, key: &str) -> f64 {
		// Validation rejects non-finite numbers, including missing or empty controls.
		self.text(key).parse().unwrap_or(f64::NAN)
	}

	fn place(&self, prefix: &str) -> Place {
		Place {
			name: self.text(prefix),
			lat: self.number(&format!("{prefix}-lat")),
			lon: self.number(&format!("{prefix}-lon")),
		}
	}

	fn scenario(&self) -> Scenario {
		Scenario {
			name: self.text("scenario"),
			low: self.number("low"),
			high: self.number("high"),
			assumption: self.text("assumption"),
		}
	}
}

fn place_fields(name: &'static str, title: &'static str, place: Option<&Place>) -> impl IntoView {
	view! {
		<div class="place-fields" role="group" aria-label=title>
			<label>{title}<input name=name required maxlength="120" value=place.map(|p| p.name.clone())/></label>
			<label>"Latitude"<input aria-describedby="degrees" type="number" step="any" min="-90" max="90" required name=format!("{name}-lat") value=place.map(|p| p.lat)/></label>
			<label>"Longitude"<input aria-describedby="degrees" type="number" step="any" min="-180" max="180" required name=format!("{name}-lon") value=place.map(|p| p.lon)/></label>
		</div>
	}
}

fn case_fields(kind: RwSignal<Kind>, case: Option<&Investigation>) -> impl IntoView {
	let question = case.map(|c| c.question.clone()).unwrap_or_default();
	let height = move || kind.get() == Kind::Horizon;
	let input_type = move || if height() { "number" } else { "text" };
	view! {
		<div class="fields">
			<div class="case-details">
				<div class="case-title">
					{case.is_none().then(|| view! {
						<label>"Model"
							<select on:change=move |event| kind.set(match event_target_value(&event).as_str() {
								"Sound" => Kind::Sound, "Sightline" => Kind::Horizon, _ => Kind::Journey,
							})>
								{[Kind::Journey,Kind::Sound,Kind::Horizon].into_iter().map(|k| view! {<option>{kind_name(k)}</option>}).collect_view()}
							</select>
						</label>
					})}
					<label>"Title"<input name="title" required maxlength="160" value=case.map(|c| c.title.clone())/></label>
				</div>
				<label>"Question"<textarea name="question" required maxlength="1000" rows="2" prop:value=question></textarea></label>
				<p id="degrees">"Decimal degrees. Use negative values for south and west."</p>
				<plumb-locator></plumb-locator>
				{place_fields("from","Origin",case.map(|c| &c.origin))}
				{place_fields("to","Destination",case.map(|c| &c.destination))}
				<div class="field-pair">
					<label>{move || if height() {"Observer height (m)"} else {"Elapsed time (s)"}}
						<input name="observed" aria-describedby="measurement" required type=input_type min="0" step="any" value=case.map(|c| c.observed)/>
					</label>
					<label>{move || if height() {"Tolerance (± m)"} else {"Tolerance (± s)"}}
						<input name="tolerance" aria-describedby="measurement" required type=input_type min="0" step="any" value=case.map_or(0., |c| c.tolerance)/>
					</label>
				</div>
				<p id="measurement">{move || if height() {"Use metres for both heights and tolerance."} else {"Enter seconds or HH:MM:SS for either value."}}</p>
			</div>
			{case.is_none().then(|| view! {
				<div class="first-scenario">
					<h3>"First scenario"</h3>
					<p>"Add other scenarios and evidence after you create the case."</p>
					{scenario_fields(kind,None)}
				</div>
			})}
		</div>
	}
}

fn scenario_fields(kind: RwSignal<Kind>, scenario: Option<&Scenario>) -> impl IntoView {
	let assumption = scenario.map(|s| s.assumption.clone()).unwrap_or_default();
	view! {
		<div class="fields">
			<label>"Scenario name"<input name="scenario" maxlength="120" required value=scenario.map(|s| s.name.clone())/></label>
			<p id="range">{move || format!("{} in {}. For a single estimate, enter it twice.",quantity(kind.get()),units(kind.get()))}</p>
			<div class="field-pair">
				<label>"Minimum"<input aria-describedby="range" name="low" type="number" required min="0" step="any" value=scenario.map(|s| s.low)/></label>
				<label>"Maximum"<input aria-describedby="range" name="high" type="number" required min="0" step="any" value=scenario.map(|s| s.high)/></label>
			</div>
			<label>"Assumption"<textarea name="assumption" required maxlength="1000" rows="3" prop:value=assumption></textarea></label>
		</div>
	}
}

fn evidence_fields(case: &Investigation, entry: Option<&Evidence>) -> impl IntoView {
	let note = entry.map(|e| e.note.clone()).unwrap_or_default();
	view! {
		<div class="fields">
			<label>"Source"<input name="source" maxlength="160" required value=entry.map(|e| e.source.clone())/></label>
			<label>"Public HTTPS link (optional)"<input name="url" type="url" value=entry.map(|e| e.url.clone())/></label>
			<label>"Note"<textarea name="note" required maxlength="2000" rows="3" prop:value=note></textarea></label>
			<label>"Source group"<input name="group" required maxlength="120" value=entry.map(|e| e.group.clone())/></label>
			<p>"Use the same group for sources based on the same record."</p>
			{case.scenarios.iter().enumerate().map(|(i, scenario)| {
				let selected = entry.map_or(Stance::Neutral, |e| e.stances[i]);
				view! {
					<label>{scenario.name.clone()}
						<select name=format!("stance-{i}")>
							{[Stance::Neutral, Stance::Supports, Stance::Challenges].into_iter().map(|stance| view! {
								<option selected=stance==selected>{format!("{stance:?}")}</option>
							}).collect_view()}
						</select>
					</label>
				}
			}).collect_view()}
		</div>
	}
}

#[cfg(test)]
mod tests {
	use super::elapsed_seconds;

	#[test]
	fn durations_preserve_seconds_fractions_and_multi_day_times() {
		assert_eq!(elapsed_seconds("10379"), Some(10379.));
		assert_eq!(elapsed_seconds("02:52:59"), Some(10379.));
		assert_eq!(elapsed_seconds("1:01:02.25"), Some(3662.25));
		assert_eq!(elapsed_seconds("25:00:00"), Some(90000.));
		assert_eq!(elapsed_seconds("0.000001"), Some(0.000001));
		assert_eq!(elapsed_seconds("00:00:00"), Some(0.));
	}

	#[test]
	fn durations_reject_ambiguous_or_invalid_fields() {
		for input in [
			"",
			"NaN",
			"inf",
			"-1",
			"1:20",
			"1:2:00",
			"1:00:0",
			"0:60:00",
			"0:00:60",
			"-1:00:01",
			"1:00:1e1",
			"1:00:01.",
			"1:00:01:00",
		] {
			assert_eq!(elapsed_seconds(input), None, "{input}");
		}
	}
}
