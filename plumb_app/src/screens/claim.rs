use std::collections::BTreeMap;
use std::sync::Arc;

use leptoskit::prelude::*;
use leptoskit::rpc::client::call;
use leptoskit::rpc::client::use_rpc_query;
use plumb_backend::rpc::breaks::CountBreaks;
use plumb_backend::rpc::breaks::SaveBreak;
use plumb_engine::BreakGoal;
use plumb_engine::BreakPoint;
use plumb_engine::BreakPointRequest;
use plumb_engine::Finding;
use plumb_engine::Inputs;
use plumb_engine::InstrumentId;
use plumb_engine::Span;
use plumb_engine::analysis::Direction;
use plumb_engine::describe;
use plumb_shared::case::CaseDocument;
use plumb_shared::case::Claim;
use plumb_shared::case::PhysicsCheck;
use plumb_shared::records::BreakInput;

use super::case::Sources;
use super::globe;
use crate::globe::Scene;
use crate::routes::Navigation;
use crate::routes::Route;
use crate::ui::bob::Lean;
use crate::ui::controls::Divider;
use crate::ui::controls::PillGroup;
use crate::ui::controls::PillOption;
use crate::ui::dial::DialActions;
use crate::ui::dial::DialLegend;
use crate::ui::dial::LiveDial;
use crate::ui::dial_state::DialSpec;
use crate::ui::dial_state::DialState;
use crate::ui::dial_state::PresetKind;
use crate::ui::dial_state::Zone;
use crate::ui::investigation::Body;
use crate::ui::investigation::Caption;
use crate::ui::investigation::ClaimTitle;
use crate::ui::investigation::CopyText;
use crate::ui::investigation::Section;
use crate::ui::readout::Goal;
use crate::ui::readout::Readout;
use crate::ui::readout::ReadoutModel;
use crate::ui::readout::ReadoutState;

type Evaluation = Result<Finding, String>;

#[derive(Clone)]
struct Run {
	inputs: Inputs,
	finding: Evaluation,
	revision: u64,
	updating: bool,
}

#[derive(Clone, Default)]
struct Search {
	serial: u64,
	active: Option<(String, PresetKind)>,
	message: Option<String>,
	presets: BTreeMap<String, ResolvedPresets>,
}

#[derive(Clone)]
struct ResolvedPresets {
	other_inputs: Inputs,
	edge: f64,
	crossing: Option<f64>,
}

impl Search {
	fn presets_for(&self, key: &str, mut inputs: Inputs) -> Option<&ResolvedPresets> {
		inputs.0.remove(key);
		self.presets
			.get(key)
			.filter(|preset| preset.other_inputs == inputs)
	}

	fn status(&self) -> Option<Element> {
		self.active
			.as_ref()
			.map(|_| Status("Finding the break point… Press the preset again to cancel."))
	}
}

#[derive(Clone, Default)]
struct Save {
	pending: bool,
	message: Option<String>,
}

#[derive(Clone)]
struct Play {
	dials: Vec<RwSignal<DialState>>,
	baseline: Inputs,
	instrument: InstrumentId,
	run: RwSignal<Run>,
	search: RwSignal<Search>,
}

impl Play {
	fn inputs(&self) -> Inputs {
		let mut inputs = self.baseline.clone();
		for dial in &self.dials {
			dial.with_untracked(|dial| inputs.set(&dial.spec().key, dial.value()));
		}
		inputs
	}

	fn changed(&self) {
		self.search.update(|search| {
			search.serial += 1;
			search.active = None;
			search.message = None;
		});
		let inputs = self.inputs();
		let revision = self.run.with_untracked(|run| run.revision) + 1;
		self.run.update(|run| {
			run.revision = revision;
			run.updating = true;
		});
		let instrument = self.instrument;
		let run = self.run;
		let still_current = move || {
			run.try_with_untracked(|current| current.revision == revision)
				.unwrap_or(false)
		};
		let finish = move |inputs, finding| {
			if still_current() {
				run.try_set(Run {
					inputs,
					finding,
					revision,
					updating: false,
				});
			}
		};
		#[cfg(all(
			target_arch = "wasm32",
			feature = "hydrate",
			not(feature = "extension")
		))]
		spawn(async move {
			let finding = super::compute::run(instrument, &inputs).await;
			finish(inputs, finding);
		});
		#[cfg(not(all(
			target_arch = "wasm32",
			feature = "hydrate",
			not(feature = "extension")
		)))]
		{
			let finding =
				plumb_engine::evaluate(instrument, &inputs).map_err(|error| error.to_string());
			finish(inputs, finding);
		}
	}

	fn reset(&self) {
		for dial in &self.dials {
			dial.update(|dial| {
				dial.reset();
			});
		}
		self.changed();
	}

	fn preset(
		&self,
		dial: RwSignal<DialState>,
		kind: PresetKind,
		goal: Goal,
		plausible: Option<Span>,
	) {
		if kind == PresetKind::Reported {
			dial.update(|dial| {
				dial.reset();
			});
			self.changed();
			return;
		}
		// These guests run the engine on their UI turn. A full search can take seconds.
		if cfg!(all(
			target_arch = "wasm32",
			any(feature = "native", feature = "extension")
		)) {
			if kind == PresetKind::Limit {
				dial.update(|dial| {
					dial.apply(kind);
				});
				self.changed();
			} else {
				self.search.update(|search| {
					search.message =
						Some("Open this claim in Plumb on the web to find a break point.".into());
				});
			}
			return;
		}
		let dial_spec = dial.with_untracked(|dial| dial.spec().clone());
		let active = (dial_spec.key.clone(), kind);
		if self
			.search
			.with_untracked(|search| search.active.as_ref() == Some(&active))
		{
			self.cancel_search(None);
			return;
		}

		let resolved = self
			.search
			.with_untracked(|search| search.presets_for(&dial_spec.key, self.inputs()).cloned());
		if let Some(resolved) = resolved {
			self.apply_presets(dial, kind, &resolved);
			return;
		}

		let serial = self.search.with_untracked(|search| search.serial) + 1;
		self.search.update(|search| {
			search.serial = serial;
			search.active = Some(active);
			search.message = None;
		});
		let mut inputs = self.inputs();
		inputs.set(&dial_spec.key, dial_spec.reported);
		let request = BreakPointRequest {
			instrument: self.instrument,
			inputs,
			key: dial_spec.key,
			goal: match goal {
				Goal::Break => BreakGoal::Breaks,
				Goal::Save => BreakGoal::Holds,
			},
			reported: Some(dial_spec.reported),
			plausible,
		};

		#[cfg(all(
			target_arch = "wasm32",
			feature = "hydrate",
			not(feature = "extension")
		))]
		{
			let play = self.clone();
			spawn(async move {
				if !play.search_is_current(serial) {
					return;
				}
				let result = super::compute::search(&request).await;
				play.finish_search(serial, dial, kind, result.map_err(|_| ()));
			});
		}
		#[cfg(not(all(
			target_arch = "wasm32",
			feature = "hydrate",
			not(feature = "extension")
		)))]
		{
			let result = plumb_engine::break_point(&request);
			self.finish_search(serial, dial, kind, result.map_err(|_| ()));
		}
	}

	fn cancel_search(&self, message: Option<String>) {
		self.search.update(|search| {
			search.serial += 1;
			search.active = None;
			search.message = message;
		});
		#[cfg(all(
			target_arch = "wasm32",
			feature = "hydrate",
			not(feature = "extension")
		))]
		super::compute::cancel_search();
	}

	fn search_is_current(&self, serial: u64) -> bool {
		self.search
			.try_with_untracked(|search| search.serial == serial)
			.unwrap_or(false)
	}

	fn finish_search(
		&self,
		serial: u64,
		dial: RwSignal<DialState>,
		kind: PresetKind,
		result: Result<BreakPoint, ()>,
	) {
		if !self.search_is_current(serial) {
			return;
		}
		let crossing = match result {
			Ok(point) if point.already_met && kind == PresetKind::Flip => {
				self.search.update(|search| {
					search.active = None;
					search.message = Some("These dials have already reached that verdict.".into());
				});
				return;
			}
			Ok(point) => {
				match point.nearest {
					Some(Direction::Above) => point.above,
					Some(Direction::Below) => point.below,
					None => None,
				}
			}
			Err(()) => {
				self.search.update(|search| {
					search.active = None;
					search.message = Some("The break point couldn't be found. Try again.".into());
				});
				return;
			}
		};
		let spec = dial.with_untracked(|dial| dial.spec().clone());
		let crossing = crossing.map(|crossing| crossing.value);
		let edge = if crossing.is_some_and(|value| value < spec.reported) {
			spec.possible_low
		} else {
			spec.possible_high
		};
		let mut other_inputs = self.inputs();
		other_inputs.0.remove(&spec.key);
		let resolved = ResolvedPresets {
			other_inputs,
			edge,
			crossing,
		};
		self.search.update(|search| {
			search.presets.insert(spec.key, resolved.clone());
		});
		self.apply_presets(dial, kind, &resolved);
	}

	fn apply_presets(
		&self,
		dial: RwSignal<DialState>,
		kind: PresetKind,
		resolved: &ResolvedPresets,
	) {
		let value = if kind == PresetKind::Limit {
			Some(resolved.edge)
		} else {
			resolved.crossing
		};
		if let Some(value) = value {
			dial.update(|dial| dial.set_preset_value(value));
			self.changed();
			if kind == PresetKind::Flip {
				let value = dial.with_untracked(DialState::value_text);
				self.search.update(|search| {
					search.message = Some(format!("The computed crossing is at {value}."));
				});
			}
		} else {
			self.search.update(|search| {
				search.active = None;
				search.message = Some("Nothing on this dial reaches that verdict with the other dials where they are.".into());
			});
		}
	}
}

fn dial_specs(check: &PhysicsCheck) -> Vec<DialSpec> {
	let catalogue = describe(check.instrument);
	check
		.dials
		.iter()
		.filter_map(|key| {
			let mut input = catalogue
				.inputs
				.iter()
				.find(|input| &input.key == key)?
				.clone();
			let assumption = check.assumptions.get(key)?;
			input.plausible = assumption.plausible;
			let baseline = check.inputs.get(key)?;
			input.reported = Some(baseline);
			let width = (input.plausible.high - input.plausible.low)
				.max(baseline.abs() * 0.05)
				.max((input.hard.max - input.hard.min).min(1.0));
			input.hard.min = input
				.hard
				.min
				.max((baseline.min(input.plausible.low)) - width * 2.0);
			input.hard.max = input
				.hard
				.max
				.min((baseline.max(input.plausible.high)) + width * 2.0);
			DialSpec::from_input(&input)
				.ok()
				.map(|spec| spec.with_edge("documented range"))
		})
		.collect()
}

pub(super) fn physics_claim(
	navigation: &Navigation,
	document: &CaseDocument,
	claim: &Claim,
	check: &PhysicsCheck,
	baseline: &Finding,
	offline: bool,
	map: &mut Scene,
) -> (Element, Element) {
	let key = (&document.slug, &claim.id);
	let specs = remember_keyed(&key, || dial_specs(check));
	let dials = specs.with(|specs| {
		specs
			.iter()
			.map(|spec| remember_keyed(&(&key, &spec.key), || DialState::new(spec.clone())))
			.collect()
	});
	let play = Play {
		dials,
		baseline: check.inputs.clone(),
		instrument: check.instrument,
		run: remember_keyed(&key, || {
			#[cfg(all(
				target_arch = "wasm32",
				feature = "hydrate",
				not(feature = "extension")
			))]
			super::compute::warm();
			Run {
				inputs: check.inputs.clone(),
				finding: Ok(baseline.clone()),
				revision: 0,
				updating: false,
			}
		}),
		search: remember_keyed(&key, Search::default),
	};
	let count = (!offline).then(|| {
		use_rpc_query({
			let case_slug = document.slug.clone();
			let claim_id = claim.id.clone();
			move || {
				CountBreaks {
					case_slug: case_slug.clone(),
					claim_id: claim_id.clone(),
				}
			}
		})
	});
	let save = remember_keyed(&key, Save::default);
	let count_result = count.and_then(|count| count.data());
	let save_state = save.get();
	let run = play.run.get();
	let search = play.search.get();
	let goal = Goal::for_verdict(baseline.verdict);
	let dials = play.dials.iter().map(Get::get).collect::<Vec<_>>();
	let rulers = claim_rulers(key, &play, &dials, run.updating);
	let current = run.finding.as_ref().unwrap_or(baseline);
	let current_inputs = play.inputs();
	let mut headline = View()
		.class("gap-2")
		.child(ClaimTitle(claim.statement.clone()));
	if globe::ready() && run.finding.is_ok() {
		if run.inputs != check.inputs {
			globe::add_reported_paths(map, baseline);
		}
		globe::add_claim_finding(map, current, run.inputs != check.inputs);
	}
	if run.updating {
		headline = headline.child(Status("Checking these settings…"));
	}
	if let Err(error) = &run.finding {
		headline = headline.child(Alert(format!(
			"This combination couldn't be checked. {error}"
		)));
	}
	let play_reset = play.clone();
	let on_save = {
		let sign_in = crate::auth::current().map(|screens| screens.sign_in);
		let client = sign_in.map(|_| leptoskit::query::use_query_client());
		let input = BreakInput {
			case_slug: document.slug.clone(),
			claim_id: claim.id.clone(),
			inputs: run.inputs.clone(),
			note: None,
		};
		let navigation = navigation.clone();
		let locked = run.updating || run.finding.is_err() || save_state.pending;
		move || {
			if locked || save.with_untracked(|save| save.pending) {
				return;
			}
			if offline {
				save.set(Save {
					pending: false,
					message: Some("Reconnect to save this result.".into()),
				});
				return;
			}
			if !sign_in.is_some_and(|sign_in| sign_in.is_signed_in()) {
				navigation.navigate(Route::SignIn);
				return;
			}
			save.set(Save {
				pending: true,
				message: None,
			});
			let client = client.clone();
			let request = call(SaveBreak {
				input: input.clone(),
			});
			spawn(async move {
				let result = request.await;
				if result.is_ok()
					&& let Some(client) = client
				{
					client
						.invalidate_scope(&leptoskit::rpc::client::query_scope::<CountBreaks>())
						.await;
				}
				save.try_set(Save {
					pending: false,
					message: Some(if result.is_ok() {
						"Saved to the case.".into()
					} else {
						"The result couldn't be saved. Try again.".into()
					}),
				});
			});
		}
	};
	let moved = dials.iter().any(DialState::is_moved);
	if moved {
		let reported = readout(goal, baseline, &[], document, claim);
		headline = headline.child(crate::ui::readout::ReportedFinding(
			reported.verdict,
			reported.metric,
		));
	}
	if run.finding.is_ok() && (!moved || !run.updating) {
		headline = headline.child(Readout(
			readout(goal, current, &dials, document, claim),
			on_save,
			move || play_reset.reset(),
		));
	}
	if save_state.pending {
		headline = headline.child(Status("Saving…"));
	}
	if let Some(message) = save_state.message {
		headline = headline.child(Status(message));
	}
	let mut body = View();
	if !dials.is_empty() {
		let selected = remember_keyed(&key, || 0_usize);
		let active = selected.get().min(dials.len() - 1);
		let options = dials
			.iter()
			.enumerate()
			.map(|(index, dial)| {
				let label = dial.spec().label.as_str();
				let short = label
					.split_once(" between ")
					.or_else(|| label.split_once(" per "))
					.map_or(label, |(short, _)| short);
				PillOption::new(&index.to_string(), short).marked(dial.is_moved())
			})
			.collect();
		let picker = PillGroup("Dials".into(), options, active.to_string(), move |id| {
			if let Ok(index) = id.parse() {
				selected.set(index);
			}
		})
		.class("min-[760px]:hidden");
		body = body
			.child(
				Body(vec![Section(
					goal.heading().into(),
					vec![CopyText(goal.instruction().into()), DialLegend()],
				)])
				.class("hidden min-[760px]:flex"),
			)
			.child(
				View()
					.class("gap-1 px-4 pt-2 min-[760px]:hidden")
					.child(
						View()
							.class("flex-row flex-wrap items-center gap-2")
							.child(Text(goal.heading()).class(format!(
								"text-sm font-semibold {}",
								crate::ui::theme::color::INK.text
							)))
							.child(DialLegend()),
					)
					.children((dials.len() > 1).then_some(picker)),
			);
		body = body.children(search.status().map(|status| Body(vec![status])));
		for (index, (dial, signal)) in dials.iter().zip(&play.dials).enumerate() {
			let signal = *signal;
			let plausible = check
				.assumptions
				.get(&dial.spec().key)
				.map(|entry| entry.plausible);
			let changed = play.clone();
			let set = play.clone();
			let dial_key = &dial.spec().key;
			let resolved = search.presets_for(dial_key, current_inputs.clone());
			let finding = search
				.active
				.as_ref()
				.filter(|(key, _)| key == dial_key)
				.map(|(_, kind)| *kind);
			let local_only = cfg!(all(
				target_arch = "wasm32",
				any(feature = "native", feature = "extension")
			));
			let limit = if finding == Some(PresetKind::Limit) {
				"Computing…".into()
			} else if local_only {
				dial.preset_text(dial.limit())
			} else {
				resolved.map_or_else(
					|| "Compute value".into(),
					|values| dial.preset_text(values.edge),
				)
			};
			let flip = if finding == Some(PresetKind::Flip) {
				"Computing…".into()
			} else if local_only {
				"On web".into()
			} else {
				resolved.map_or_else(
					|| "Compute value".into(),
					|values| {
						values
							.crossing
							.map_or_else(|| "No crossing".into(), |value| dial.preset_text(value))
					},
				)
			};
			let action = DialActions {
				changed: Arc::new(move || changed.changed()),
				preset: Arc::new(move |kind| set.preset(signal, kind, goal, plausible)),
				flip_label: if goal == Goal::Break {
					"Breaks here"
				} else {
					"Holds here"
				},
				finding,
				limit,
				flip,
				ruler: rulers.get(index).cloned(),
				verdict: (!run.updating).then_some(current.verdict),
			};
			let visibility = if index == active {
				""
			} else {
				"hidden min-[760px]:flex"
			};
			body = body.child(
				View()
					.class(visibility)
					.child(LiveDial(
						signal,
						format!("dial-{}", dial.spec().key),
						action,
					))
					.child(Divider(16)),
			);
		}
	} else {
		body = body.child(Body(vec![CopyText(
			"This check has no adjustable inputs.".into(),
		)]));
	}
	body = body.children(search_notice(search.message));
	let mut source_ids = claim.source_ids.clone();
	for assumption in check.assumptions.values() {
		for source in &assumption.source_ids {
			if !source_ids.contains(source) {
				source_ids.push(source.clone());
			}
		}
	}
	let difficulty = if current.difficulties.is_empty() {
		vec![CopyText(current.summary.clone())]
	} else {
		current
			.difficulties
			.iter()
			.map(|item| CopyText(item.explanation.clone()))
			.collect()
	};
	let assumptions = current
		.assumptions
		.iter()
		.map(|item| CopyText(format!("· {}", item.text)))
		.collect();
	let limits = current
		.limits
		.iter()
		.map(|item| CopyText(item.clone()))
		.collect();
	let count = count_result.map_or_else(
		|| {
			if offline || count.is_some_and(|count| count.error().is_some()) {
				"Saved breaks unavailable.".into()
			} else {
				"Counting saved breaks…".into()
			}
		},
		|count| {
			if count == 1 {
				"1 saved break".into()
			} else {
				format!("{count} saved breaks")
			}
		},
	);
	body = body.child(Body(vec![
		Section("Where the difficulty is".into(), difficulty),
		Section("Under these assumptions".into(), assumptions),
		Section("What the model leaves out".into(), limits),
		Sources(document, source_ids),
		Caption(count),
	]));
	(headline, body)
}

fn claim_rulers(
	key: (&String, &String),
	play: &Play,
	dials: &[DialState],
	updating: bool,
) -> Vec<crate::ui::dial::Ruler> {
	#[cfg(all(
		target_arch = "wasm32",
		feature = "hydrate",
		not(feature = "extension")
	))]
	return super::ruler::rulers(
		(key.0.as_str(), key.1.as_str()),
		play.instrument,
		&play.inputs(),
		dials,
		updating,
	);
	#[cfg(not(all(
		target_arch = "wasm32",
		feature = "hydrate",
		not(feature = "extension")
	)))]
	{
		let _ = (key, play, updating);
		vec![crate::ui::dial::Ruler::unavailable(); dials.len()]
	}
}

fn readout(
	goal: Goal,
	finding: &Finding,
	dials: &[DialState],
	document: &CaseDocument,
	claim: &Claim,
) -> ReadoutModel {
	let (metric, unit, lean) = finding.margins.first().map_or_else(
		|| ("—".into(), "".into(), Lean::resting(finding.verdict)),
		|margin| {
			(
				round_measurements(&margin.required_text),
				format!(
					"of {} available",
					round_measurements(&margin.available_text)
				),
				if margin.status == finding.verdict {
					Lean::from_utilisation(margin.utilisation)
				} else {
					Lean::resting(finding.verdict)
				},
			)
		},
	);
	let moved = dials
		.iter()
		.filter(|dial| dial.is_moved())
		.collect::<Vec<_>>();
	let outside = moved
		.iter()
		.filter(|dial| dial.zone() == Zone::Beyond)
		.collect::<Vec<_>>();
	let state = ReadoutState::classify(
		goal,
		finding.verdict,
		!moved.is_empty(),
		!outside.is_empty(),
	);
	match state {
		ReadoutState::FlippedInside => {
			let settle = document
				.unknowns
				.iter()
				.find(|unknown| unknown.claim_ids.contains(&claim.id))
				.map_or_else(
					|| "a more precise measurement of the inputs you changed",
					|unknown| unknown.would_settle.trim_end_matches('.'),
				);
			let changes = moved
				.iter()
				.map(|dial| {
					format!(
						"{} changed from {} to {}",
						dial.spec().label,
						dial.spec().format(dial.spec().reported),
						dial.value_text()
					)
				})
				.collect::<Vec<_>>()
				.join(" and ");
			ReadoutModel::flipped_inside(
				goal,
				finding.verdict,
				lean,
				&metric,
				&unit,
				&changes,
				settle,
			)
		}
		ReadoutState::FlippedPastEdge => {
			let edges = outside
				.iter()
				.map(|dial| {
					let spec = dial.spec();
					let edge = if dial.value() < spec.possible_low {
						spec.possible_low
					} else {
						spec.possible_high
					};
					format!(
						"{} is at {}, past the documented limit of {}",
						spec.label,
						dial.value_text(),
						spec.format(edge)
					)
				})
				.collect::<Vec<_>>()
				.join(" and ");
			ReadoutModel::flipped_past_edge(goal, finding.verdict, lean, &metric, &unit, &edges)
		}
		ReadoutState::AtReported | ReadoutState::Pushed => {
			ReadoutModel::pushing(
				goal,
				state,
				finding.verdict,
				lean,
				&metric,
				&unit,
				&round_measurements(&finding.summary),
			)
		}
	}
}

/// Readout prose uses three significant figures. The model and dial retain their exact values.
fn round_measurements(mut text: &str) -> String {
	let mut shown = String::with_capacity(text.len());
	while let Some(start) = text.find(|character: char| character.is_ascii_digit()) {
		shown.push_str(&text[..start]);
		text = &text[start..];
		let whole = text.bytes().take_while(u8::is_ascii_digit).count();
		let end = if text[whole..].starts_with('.') {
			let fraction = text[whole + 1..]
				.bytes()
				.take_while(u8::is_ascii_digit)
				.count();
			if fraction > 0 {
				whole + 1 + fraction
			} else {
				whole
			}
		} else {
			whole
		};
		let number = &text[..end];
		text = &text[end..];
		let Ok(value) = number.parse::<f64>() else {
			shown.push_str(number);
			continue;
		};
		if !value.is_finite() || value <= 0.0 || text.starts_with(['e', 'E']) {
			shown.push_str(number);
			continue;
		}
		let places = (2.0 - value.log10().floor()).clamp(-300.0, 16.0) as i32;
		let factor = 10_f64.powi(places);
		let rounded = (value * factor).round() / factor;
		let mut display = format!("{rounded:.*}", places.max(0) as usize);
		if display.contains('.') {
			display.truncate(display.trim_end_matches('0').trim_end_matches('.').len());
		}
		shown.push_str(&display);
	}
	shown.push_str(text);
	shown
}

fn search_notice(message: Option<String>) -> Option<Element> {
	message.map(|message| Body(vec![Status(message)]))
}

fn spawn(task: impl Future<Output = ()> + 'static) {
	#[cfg(all(target_arch = "wasm32", feature = "native", not(feature = "web")))]
	leptoskit::guest::spawn(task);
	#[cfg(not(all(target_arch = "wasm32", feature = "native", not(feature = "web"))))]
	leptoskit::leptos::task::spawn_local(task);
}

#[cfg(test)]
mod tests {
	use leptoskit_testing::Queries;
	use leptoskit_testing::WidgetTester;
	use plumb_shared::case::ClaimCheck;

	use super::*;

	#[test]
	fn readout_rounding_preserves_units_punctuation_and_relative_precision() {
		assert_eq!(
			round_measurements(
				"Uses 0.1159 s of 0.3568 s. The offset was -1.884 s and the mass 532.9 t."
			),
			"Uses 0.116 s of 0.357 s. The offset was -1.88 s and the mass 533 t."
		);
	}

	fn harbour() -> (Play, RwSignal<DialState>) {
		let fixture = crate::screens::data::fixture();
		let ClaimCheck::Physics(check) = &fixture.document.claims[0].check else {
			panic!("expected harbour physics");
		};
		let dials = dial_specs(check)
			.into_iter()
			.map(|spec| RwSignal::new(DialState::new(spec)))
			.collect::<Vec<_>>();
		let distance = dials
			.iter()
			.copied()
			.find(|dial| dial.with_untracked(|dial| dial.spec().key == "distance"))
			.unwrap();
		let play = Play {
			dials,
			baseline: check.inputs.clone(),
			instrument: check.instrument,
			run: RwSignal::new(Run {
				inputs: check.inputs.clone(),
				finding: Ok(fixture.findings["sound-delay"].clone()),
				revision: 0,
				updating: false,
			}),
			search: RwSignal::new(Search::default()),
		};
		(play, distance)
	}

	fn pending(play: &Play, serial: u64) {
		play.search.set(Search {
			serial,
			active: Some(("distance".into(), PresetKind::Flip)),
			..Search::default()
		});
	}

	#[test]
	fn pending_search_is_visible_and_pressing_the_same_preset_cancels_it() {
		let _owner = crate::ui::testing::owner();
		let (play, distance) = harbour();
		let search = play.search;
		let mut tester = WidgetTester::new(
			move || search.get().status().unwrap_or_else(View),
			390.0,
			844.0,
		)
		.unwrap();
		let message = "Finding the break point… Press the preset again to cancel.";

		pending(&play, 1);
		tester.pump();
		assert!(tester.get_by_text(message).is_ok());

		play.preset(distance, PresetKind::Flip, Goal::Break, None);
		play.finish_search(1, distance, PresetKind::Flip, Err(()));
		tester.pump();
		assert!(tester.get_by_text(message).is_err());
		assert_eq!(distance.with_untracked(DialState::value), 3000.0);
		assert!(
			search.with_untracked(|search| search.active.is_none() && search.message.is_none())
		);
	}

	#[test]
	fn local_presets_find_the_crossing_and_use_its_side_of_the_range() {
		let _owner = crate::ui::testing::owner();
		let (play, distance) = harbour();

		play.preset(distance, PresetKind::Flip, Goal::Break, None);
		assert!(distance.with_untracked(|dial| (3080.0..3090.0).contains(&dial.value())));
		assert_eq!(
			play.run
				.with_untracked(|run| run.finding.as_ref().unwrap().verdict),
			Goal::Break.target()
		);

		play.preset(distance, PresetKind::Reported, Goal::Break, None);
		play.preset(distance, PresetKind::Limit, Goal::Break, None);
		distance.with_untracked(|dial| assert_eq!(dial.value(), dial.spec().possible_high));
	}

	#[test]
	fn a_superseded_search_cannot_move_the_dial_or_replace_the_message() {
		let _owner = crate::ui::testing::owner();
		let (play, distance) = harbour();
		let crossing = plumb_engine::break_point(&BreakPointRequest {
			instrument: play.instrument,
			inputs: play.inputs(),
			key: "distance".into(),
			goal: BreakGoal::Breaks,
			reported: None,
			plausible: None,
		})
		.unwrap();
		pending(&play, 1);

		play.preset(distance, PresetKind::Reported, Goal::Break, None);
		play.finish_search(1, distance, PresetKind::Flip, Ok(crossing));
		play.finish_search(1, distance, PresetKind::Flip, Err(()));

		assert!(
			play.search
				.with_untracked(|search| search.message.is_none())
		);
		assert_eq!(distance.with_untracked(DialState::value), 3000.0);
	}

	#[test]
	fn unsuccessful_searches_leave_the_dial_and_show_the_reason() {
		let _owner = crate::ui::testing::owner();
		let (play, distance) = harbour();
		let search = play.search;
		let mut tester = WidgetTester::new(
			move || search_notice(search.get().message).unwrap_or_else(View),
			390.0,
			844.0,
		)
		.unwrap();
		let point = BreakPoint {
			instrument: play.instrument,
			key: "distance".into(),
			label: "Distance".into(),
			start_value: 3000.0,
			reported: 3000.0,
			plausible: Span::new(2700.0, 3000.0, 3300.0),
			start_verdict: Goal::Save.target(),
			goal: BreakGoal::Breaks,
			already_met: false,
			below: None,
			above: None,
			nearest: None,
			summary: String::new(),
		};

		pending(&play, 1);
		play.finish_search(1, distance, PresetKind::Flip, Ok(point));
		tester.pump();
		assert!(
			tester
				.get_by_text(
					"Nothing on this dial reaches that verdict with the other dials where they are."
				)
				.is_ok()
		);
		assert_eq!(distance.with_untracked(DialState::value), 3000.0);

		pending(&play, 2);
		play.finish_search(2, distance, PresetKind::Flip, Err(()));
		tester.pump();
		assert!(
			tester
				.get_by_text("The break point couldn't be found. Try again.")
				.is_ok()
		);
		assert_eq!(distance.with_untracked(DialState::value), 3000.0);
	}
}
