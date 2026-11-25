//! Verdict samples for the exact settings a ruler's segments select.

use leptoskit::prelude::*;
use plumb_engine::Inputs;
use plumb_engine::InstrumentId;

use super::compute::Task;
use super::compute::samples;
use crate::ui::dial::Ruler;
use crate::ui::dial::Sample;
use crate::ui::dial_state::DialState;
use crate::ui::dial_state::SEGMENTS;

thread_local! {
	static NEXT_SESSION: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

#[derive(Clone, PartialEq)]
struct Plan {
	key: String,
	fixed: Inputs,
	values: Vec<f64>,
}

#[derive(Clone, Default)]
struct Scan {
	plans: Vec<Plan>,
	rulers: Vec<Ruler>,
}

pub(super) fn rulers(
	key: (&str, &str),
	instrument: InstrumentId,
	inputs: &Inputs,
	dials: &[DialState],
	updating: bool,
) -> Vec<Ruler> {
	let state = remember_keyed(&key, Scan::default);
	let requested = remember_keyed(&key, || (0_u64, Vec::<Plan>::new()));
	let work = remember_keyed(&key, Task::default);
	let plans: Vec<_> = dials
		.iter()
		.map(|dial| {
			let mut fixed = inputs.clone();
			let key = dial.spec().key.clone();
			fixed.0.remove(&key);
			Plan {
				key,
				fixed,
				values: (0..SEGMENTS)
					.map(|index| dial.segment_value(index))
					.collect(),
			}
		})
		.collect();
	let current = state.get();

	let issued = requested.with_untracked(|(serial, last)| (*serial, *last != plans));
	if !updating && issued.1 && !plans.is_empty() {
		work.set(Task::default());
		let new_plans = plans.clone();
		let serial = issued.0 + 1;
		requested.set((serial, new_plans.clone()));
		work.set(samples::spawn(async move {
			let current = || requested.try_with_untracked(|(latest, _)| *latest) == Some(serial);
			samples::pause().await;
			if !current() {
				return;
			}
			let Some(previous) = state.try_get_untracked() else {
				return;
			};
			let session = NEXT_SESSION.with(|next| {
				let id = next.get();
				next.set(id + 1);
				id.to_string()
			});
			let mut results = new_plans
				.iter()
				.map(|plan| {
					previous
						.plans
						.iter()
						.position(|old| old == plan)
						.map(|index| previous.rulers[index].clone())
						.filter(|ruler| !ruler.pending)
						.unwrap_or_else(Ruler::checking)
				})
				.collect::<Vec<_>>();
			for (index, plan) in new_plans.iter().enumerate() {
				if !results[index].pending {
					continue;
				}
				let mut last_published = samples::time();
				for values in plan.values.chunks(4) {
					if !current() {
						return;
					}
					let result =
						samples::scan(&session, instrument, &plan.fixed, &plan.key, values).await;
					if !current() {
						return;
					}
					let ruler = &mut results[index];
					let Some(verdicts) = result else {
						ruler.unavailable = true;
						break;
					};
					ruler.samples.extend(
						values
							.iter()
							.copied()
							.zip(verdicts)
							.map(|(value, verdict)| Sample { value, verdict }),
					);
					let now = samples::time();
					if now.saturating_sub(last_published) >= 250
						&& ruler.samples.len() < plan.values.len()
					{
						state.try_set(Scan {
							plans: new_plans.clone(),
							rulers: results.clone(),
						});
						last_published = now;
					}
				}
				results[index].pending = false;
				state.try_set(Scan {
					plans: new_plans.clone(),
					rulers: results.clone(),
				});
			}
		}));
	} else if updating && issued.1 && samples::CANCEL_ON_MOVE {
		work.set(Task::default());
		requested.set((issued.0 + 1, Vec::new()));
	}

	plans
		.iter()
		.map(|plan| {
			current
				.plans
				.iter()
				.position(|old| old == plan)
				.map(|index| current.rulers[index].clone())
				.unwrap_or_else(Ruler::checking)
		})
		.collect()
}
