//! Two ways of asking "how hard would reality have to be pushed?":
//! [`break_point`] (one dial, searched) and [`robustness`] (all open dials, sampled).

use std::collections::BTreeMap;
use std::collections::BTreeSet;

use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;

use crate::error::EngineError;
use crate::error::Result;
use crate::finding::Verdict;
use crate::input::InputRole;
use crate::input::InputSpec;
use crate::input::Inputs;
use crate::input::Span;
use crate::instrument::InstrumentId;
use crate::instrument::describe;
use crate::instrument::evaluate_with;
use crate::rng::Sampler;
use crate::unit::pct;

// ---------------------------------------------------------------------------------------
// Break points
// ---------------------------------------------------------------------------------------

/// What kind of change of verdict to look for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum BreakGoal {
	/// The nearest value at which the verdict becomes *Breaks*.
	Breaks,
	/// The nearest value at which the verdict becomes *Strained or worse*.
	Strained,
	/// The nearest value at which the verdict becomes *Holds* (useful when it currently breaks).
	Holds,
	/// The nearest value at which the verdict differs from the current one.
	AnyChange,
}

impl BreakGoal {
	fn met(self, v: Verdict, base: Verdict) -> bool {
		match self {
			Self::Breaks => v == Verdict::Breaks,
			Self::Strained => matches!(v, Verdict::Strained | Verdict::Breaks),
			Self::Holds => v == Verdict::Holds,
			Self::AnyChange => v != base,
		}
	}
}

/// Which way from the starting value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
	/// Lower than the starting value.
	Below,
	/// Higher than the starting value.
	Above,
}

/// A request to find where one input flips the verdict.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BreakPointRequest {
	/// The instrument.
	pub instrument: InstrumentId,
	/// The values for every other input (and the starting value of the chosen one).
	pub inputs: Inputs,
	/// The input to push.
	pub key: String,
	/// What to look for.
	pub goal: BreakGoal,
	/// What the claim says this value is. Defaults to the instrument's reported value, then
	/// to the starting value.
	#[serde(default)]
	pub reported: Option<f64>,
	/// The plausible range to measure against. Defaults to the instrument's own (presets
	/// from [`crate::vehicles`] supply tighter ones).
	#[serde(default)]
	pub plausible: Option<Span>,
}

/// Where the verdict changes, in one direction.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Crossing {
	/// Which way from the starting value this is.
	pub direction: Direction,
	/// The value at which the goal is first met (SI).
	pub value: f64,
	/// The verdict there.
	pub verdict_there: Verdict,
	/// A value a hair's breadth closer to the start, where the goal is not met. Together
	/// with `value` it brackets the change to within the search tolerance.
	pub value_before: f64,
	/// `value - starting value` (SI).
	pub change_from_start: f64,
	/// The same as a fraction of the starting value, when that is not zero.
	pub change_from_start_fraction: Option<f64>,
	/// `value - reported value` (SI).
	pub change_from_reported: f64,
	/// The same as a fraction of the reported value, when that is not zero.
	pub change_from_reported_fraction: Option<f64>,
	/// The edge of the plausible range on this side (SI).
	pub plausible_edge: f64,
	/// How far past that edge the value lies (SI). Negative means it lies inside the range.
	pub beyond_plausible_edge: f64,
	/// The same as a fraction of the edge value, when that is not zero.
	pub beyond_plausible_edge_fraction: Option<f64>,
	/// Whether the value lies outside the plausible range.
	pub outside_plausible: bool,
}

/// The answer to a break-point request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BreakPoint {
	/// The instrument.
	pub instrument: InstrumentId,
	/// The input pushed.
	pub key: String,
	/// Its plain label.
	pub label: String,
	/// The starting value (SI).
	pub start_value: f64,
	/// The reported value (SI).
	pub reported: f64,
	/// The plausible range used.
	pub plausible: Span,
	/// The verdict at the starting value.
	pub start_verdict: Verdict,
	/// What was looked for.
	pub goal: BreakGoal,
	/// True when the goal was already met at the starting value; the crossings then show where
	/// it stops being met.
	pub already_met: bool,
	/// The crossing below the starting value, if there is one in the physical range.
	pub below: Option<Crossing>,
	/// The crossing above the starting value, if there is one in the physical range.
	pub above: Option<Crossing>,
	/// Which crossing is closer, measured in widths of the plausible range.
	pub nearest: Option<Direction>,
	/// One plain sentence.
	pub summary: String,
}

const SCAN_STEPS: u32 = 96;
const BISECT_STEPS: u32 = 80;

/// Find, for one input, the values at which the verdict changes.
///
/// The search scans from the starting value to each end of the input's hard physical range
/// (96 steps, denser near the start), then narrows the first change it meets by bisection.
/// Values for which the instrument reports an error (an impossible combination) are skipped.
///
/// # Errors
///
/// Returns [`EngineError`] if the key is not an input of the instrument, or the base inputs
/// are invalid.
pub fn break_point(req: &BreakPointRequest) -> Result<BreakPoint> {
	let spec = describe(req.instrument);
	let input = spec
		.inputs
		.iter()
		.find(|i| i.key == req.key)
		.ok_or_else(|| {
			EngineError::UnknownInput {
				instrument: req.instrument.to_string(),
				key: req.key.clone(),
			}
		})?;
	let base_finding = evaluate_with(&spec, &req.inputs)?;
	let start = base_finding
		.inputs
		.get(&req.key)
		.unwrap_or_else(|| input.default_value());
	let start_verdict = base_finding.verdict;
	let reported = req.reported.or(input.reported).unwrap_or(start);
	let plausible = req.plausible.unwrap_or(input.plausible);
	if !plausible.is_ordered() {
		return Err(EngineError::invalid_request(
			"the plausible range must run from low to likely to high",
		));
	}
	let goal = req.goal;
	let already_met = goal.met(start_verdict, start_verdict) && goal != BreakGoal::AnyChange;
	let eval = |x: f64| -> Option<Verdict> {
		let inputs = req.inputs.clone().with(&req.key, x);
		evaluate_with(&spec, &inputs).ok().map(|f| f.verdict)
	};
	let changed = |v: Verdict| {
		if already_met {
			!goal.met(v, start_verdict)
		} else {
			goal.met(v, start_verdict)
		}
	};

	let search = |bound: f64| -> Option<(f64, f64, Verdict)> {
		if bound == start {
			return None;
		}
		let mut last_same = start;
		for i in 1..=SCAN_STEPS {
			let f = f64::from(i) / f64::from(SCAN_STEPS);
			let x = if i == SCAN_STEPS {
				bound
			} else {
				start + (bound - start) * f * f
			};
			let Some(v) = eval(x) else { continue };
			if changed(v) {
				let (mut same, mut diff, mut v_diff) = (last_same, x, v);
				for _ in 0..BISECT_STEPS {
					let mid = 0.5 * (same + diff);
					if mid == same || mid == diff {
						break;
					}
					match eval(mid) {
						Some(vm) if changed(vm) => {
							diff = mid;
							v_diff = vm;
						}
						Some(_) | None => same = mid,
					}
				}
				return Some((diff, same, v_diff));
			}
			last_same = x;
		}
		None
	};

	let make = |found: Option<(f64, f64, Verdict)>, direction: Direction| {
		found.map(|(value, before, verdict)| {
			let edge = match direction {
				Direction::Below => plausible.low,
				Direction::Above => plausible.high,
			};
			let beyond = match direction {
				Direction::Below => edge - value,
				Direction::Above => value - edge,
			};
			Crossing {
				direction,
				value,
				verdict_there: verdict,
				value_before: before,
				change_from_start: value - start,
				change_from_start_fraction: ratio(value - start, start),
				change_from_reported: value - reported,
				change_from_reported_fraction: ratio(value - reported, reported),
				plausible_edge: edge,
				beyond_plausible_edge: beyond,
				beyond_plausible_edge_fraction: ratio(beyond, edge),
				outside_plausible: beyond > 0.0,
			}
		})
	};
	let below = make(search(input.hard.min), Direction::Below);
	let above = make(search(input.hard.max), Direction::Above);

	let width = if plausible.is_spread() {
		plausible.high - plausible.low
	} else {
		(input.hard.max - input.hard.min).max(f64::MIN_POSITIVE)
	};
	let nearest = match (&below, &above) {
		(Some(b), Some(a)) => {
			if b.change_from_start.abs() / width <= a.change_from_start.abs() / width {
				Some(Direction::Below)
			} else {
				Some(Direction::Above)
			}
		}
		(Some(_), None) => Some(Direction::Below),
		(None, Some(_)) => Some(Direction::Above),
		(None, None) => None,
	};
	let mut bp = BreakPoint {
		instrument: req.instrument,
		key: req.key.clone(),
		label: input.label.clone(),
		start_value: start,
		reported,
		plausible,
		start_verdict,
		goal,
		already_met,
		below,
		above,
		nearest,
		summary: String::new(),
	};
	bp.summary = break_summary(&bp, input);
	Ok(bp)
}

fn ratio(delta: f64, of: f64) -> Option<f64> {
	if of.abs() > f64::EPSILON {
		Some(delta / of.abs())
	} else {
		None
	}
}

fn goal_phrase(goal: BreakGoal, already: bool) -> &'static str {
	match (goal, already) {
		(BreakGoal::Breaks, false) => "break",
		(BreakGoal::Breaks, true) => "stop breaking",
		(BreakGoal::Strained, false) => "become strained or break",
		(BreakGoal::Strained, true) => "stop being strained",
		(BreakGoal::Holds, false) => "hold comfortably",
		(BreakGoal::Holds, true) => "stop holding comfortably",
		(BreakGoal::AnyChange, _) => "change its verdict",
	}
}

fn break_summary(bp: &BreakPoint, input: &InputSpec) -> String {
	let label = &bp.label;
	let phrase = goal_phrase(bp.goal, bp.already_met);
	let Some(dir) = bp.nearest else {
		return format!(
			"No value of \"{label}\" anywhere in its physically possible range ({} to {}) makes the check {phrase}, so this input alone cannot move the verdict that way.",
			input.show(input.hard.min),
			input.show(input.hard.max)
		);
	};
	let c = match dir {
		Direction::Below => bp.below.as_ref(),
		Direction::Above => bp.above.as_ref(),
	};
	let Some(c) = c else { return String::new() };
	let moves = match dir {
		Direction::Below => "fall to",
		Direction::Above => "rise to",
	};
	let mut s = format!(
		"\"{label}\" would have to {moves} {} for the check to {phrase}",
		input.show(c.value)
	);
	if let Some(f) = c.change_from_reported_fraction {
		let rel = if f < 0.0 { "below" } else { "above" };
		s.push_str(&format!(
			": {} {rel} the reported value of {}",
			pct(f.abs()),
			input.show(bp.reported)
		));
	}
	let (edge_name, side) = match dir {
		Direction::Below => ("lowest", "below"),
		Direction::Above => ("highest", "above"),
	};
	if c.outside_plausible {
		let by = c.beyond_plausible_edge_fraction.map_or_else(
			|| input.show(c.beyond_plausible_edge.abs()),
			|f| pct(f.abs()),
		);
		s.push_str(&format!(
			", and {by} {side} the {edge_name} plausible value ({}), so reality would have to be pushed outside what is plausible",
			input.show(c.plausible_edge)
		));
	} else {
		s.push_str(&format!(
			", which is inside the plausible range (the {edge_name} plausible value is {}), so ordinary uncertainty could do it",
			input.show(c.plausible_edge)
		));
	}
	s.push('.');
	s
}

// ---------------------------------------------------------------------------------------
// Robustness
// ---------------------------------------------------------------------------------------

/// A request to sample the open inputs of an instrument.
///
/// Inputs named in `inputs` are held fixed: they are the claim. Every other measured
/// quantity with a plausible spread is sampled across its plausible range (a triangular
/// distribution peaking at the most likely value). `vary` and `ranges` override that.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RobustnessRequest {
	/// The instrument.
	pub instrument: InstrumentId,
	/// The inputs to hold fixed (the claim and any settings).
	#[serde(default)]
	pub inputs: Inputs,
	/// Sample exactly these inputs (plus any in `ranges`), whether or not they appear in `inputs`.
	#[serde(default)]
	pub vary: Option<Vec<String>>,
	/// Replacement plausible ranges, for example from a vehicle preset or a tightened range.
	#[serde(default)]
	pub ranges: BTreeMap<String, Span>,
	/// How many samples to draw, 1 to 100 000.
	#[serde(default = "default_samples")]
	pub samples: u32,
	/// The seed. The same seed always gives the same answer on every platform.
	#[serde(default)]
	pub seed: u64,
	/// For an instrument that comes after another in a real flight (a booster's return follows
	/// the ascent): the upstream flight to sample first. Each sample then draws the upstream
	/// inputs, flies the upstream instrument, and carries its results forward (see
	/// [`crate::Finding::carry_over`]) together with every input the two instruments share, so
	/// that the staging conditions, the booster's mass and its engines agree with one another
	/// in every sample. A sample whose upstream flight fails to reach its goal is counted in
	/// [`VerdictCounts::upstream_failed`] and set aside.
	#[serde(default)]
	pub upstream: Option<UpstreamRequest>,
}

/// The upstream flight of a [`RobustnessRequest`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct UpstreamRequest {
	/// The upstream instrument, for example the ascent that precedes a booster's return.
	pub instrument: InstrumentId,
	/// Its inputs held fixed (the claim, and any settings).
	#[serde(default)]
	pub inputs: Inputs,
	/// Sample exactly these upstream inputs (plus any in `ranges`).
	#[serde(default)]
	pub vary: Option<Vec<String>>,
	/// Replacement plausible ranges for upstream inputs, for example from a vehicle preset.
	#[serde(default)]
	pub ranges: BTreeMap<String, Span>,
}

fn default_samples() -> u32 {
	1000
}

/// How many samples ended in each verdict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct VerdictCounts {
	/// Samples that held.
	pub holds: u32,
	/// Samples that were strained.
	pub strained: u32,
	/// Samples that broke.
	pub breaks: u32,
	/// Samples the instrument could not judge.
	pub cant_tell: u32,
	/// Samples whose combination of values made no physical sense and were set aside.
	pub invalid: u32,
	/// Samples whose upstream flight did not reach its goal (for example, the ascent did not
	/// reach orbit), so the downstream check was never asked. Set aside.
	#[serde(default)]
	pub upstream_failed: u32,
}

/// One input that was sampled.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct VariedInput {
	/// The input key.
	pub key: String,
	/// Its plain label.
	pub label: String,
	/// The range sampled.
	pub range: Span,
	/// Among the samples that broke, the average percentile of this input within its range:
	/// 0 means the lowest values, 1 the highest, and 0.5 no tendency at all. Far from 0.5 it is
	/// where the check tends to fail. Absent when fewer than 5 samples broke.
	pub percentile_when_breaking: Option<f64>,
}

/// The result of sampling.
///
/// **This is not the probability that the event happened.** It counts how many of the sampled
/// combinations of plausible input values leave the check standing. It measures how much room
/// the physics leaves, nothing more.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Robustness {
	/// The instrument.
	pub instrument: InstrumentId,
	/// The seed used.
	pub seed: u64,
	/// How many samples were drawn.
	pub samples: u32,
	/// The count for each verdict.
	pub counts: VerdictCounts,
	/// Share of judged samples (Holds or Strained) under which the check stands, 0 to 1.
	/// Absent when no sample could be judged.
	pub share_of_samples_holding: Option<f64>,
	/// Share of judged samples under which the check holds with room to spare.
	pub share_of_samples_holding_comfortably: Option<f64>,
	/// The inputs that were sampled.
	pub varied: Vec<VariedInput>,
	/// The inputs held fixed.
	pub held_fixed: Vec<String>,
	/// What the number means and does not mean. Show it next to the number.
	pub meaning: String,
	/// One plain sentence.
	pub summary: String,
}

/// What a robustness number means; carried in every [`Robustness`].
pub const ROBUSTNESS_MEANING: &str = "This is the share of sampled combinations of plausible input values under which the check still stands. It shows how much room the physics leaves. It is not the probability that the event happened.";

/// The inputs sampled and the keys they come from.
type SamplingPlan<'a> = (Vec<(&'a InputSpec, Span)>, BTreeSet<String>);

/// Which inputs of `spec` are sampled, with their ranges: the quantities with a spread that the
/// claim does not fix, or exactly those named in `vary`, plus any with a replacement range.
fn sampling_plan<'a>(
	spec: &'a crate::instrument::InstrumentSpec,
	fixed: &Inputs,
	vary: Option<&Vec<String>>,
	ranges: &BTreeMap<String, Span>,
) -> Result<SamplingPlan<'a>> {
	let id = spec.id.to_string();
	for key in fixed
		.0
		.keys()
		.chain(ranges.keys())
		.chain(vary.into_iter().flatten())
	{
		if !spec.inputs.iter().any(|i| &i.key == key) {
			return Err(EngineError::UnknownInput {
				instrument: id,
				key: key.clone(),
			});
		}
	}
	let mut keys: BTreeSet<String> = BTreeSet::new();
	if let Some(v) = vary {
		keys.extend(v.iter().cloned());
	} else {
		for i in &spec.inputs {
			if i.role == InputRole::Quantity
				&& i.plausible.is_spread()
				&& fixed.get(&i.key).is_none()
			{
				keys.insert(i.key.clone());
			}
		}
	}
	keys.extend(ranges.keys().cloned());
	let mut plan: Vec<(&InputSpec, Span)> = Vec::new();
	for key in &keys {
		let Some(input) = spec.inputs.iter().find(|i| &i.key == key) else {
			continue;
		};
		let range = ranges.get(key).copied().unwrap_or(input.plausible);
		if !range.is_ordered() {
			return Err(EngineError::invalid_request(format!(
				"the range for \"{key}\" must run from low to likely to high"
			)));
		}
		if range.low < input.hard.min || range.high > input.hard.max {
			return Err(EngineError::OutOfRange {
				key: key.clone(),
				value: if range.low < input.hard.min {
					range.low
				} else {
					range.high
				},
				min: input.hard.min,
				max: input.hard.max,
			});
		}
		plan.push((input, range));
	}
	Ok((plan, keys))
}

/// Sample the open inputs of an instrument and count verdicts.
///
/// # Errors
///
/// Returns [`EngineError`] for a zero or oversized sample count, unknown keys, invalid ranges
/// or invalid fixed inputs.
pub fn robustness(req: &RobustnessRequest) -> Result<Robustness> {
	if req.samples == 0 || req.samples > 100_000 {
		return Err(EngineError::invalid_request(
			"the number of samples must be between 1 and 100000",
		));
	}
	let spec = describe(req.instrument);
	let id = req.instrument.to_string();
	for key in req
		.inputs
		.0
		.keys()
		.chain(req.ranges.keys())
		.chain(req.vary.iter().flatten())
	{
		if !spec.inputs.iter().any(|i| &i.key == key) {
			return Err(EngineError::UnknownInput {
				instrument: id,
				key: key.clone(),
			});
		}
	}
	let (plan, keys) = sampling_plan(&spec, &req.inputs, req.vary.as_ref(), &req.ranges)?;
	let up_spec = req.upstream.as_ref().map(|u| describe(u.instrument));
	let upstream = match (&req.upstream, &up_spec) {
		(Some(up), Some(up_spec)) => {
			let (up_plan, up_keys) =
				sampling_plan(up_spec, &up.inputs, up.vary.as_ref(), &up.ranges)?;
			evaluate_with(up_spec, &up.inputs)
				.map(|_| ())
				.or_else(|e| {
					match e {
						EngineError::Inconsistent { .. } => Ok(()),
						other => Err(other),
					}
				})?;
			Some((up, up_spec, up_plan, up_keys))
		}
		_ => None,
	};
	// Validate the fixed inputs once, up front.
	evaluate_with(&spec, &req.inputs).map(|_| ()).or_else(|e| {
		match e {
			// An invalid combination at the base is not fatal: samples may still be fine.
			EngineError::Inconsistent { .. } => Ok(()),
			other => Err(other),
		}
	})?;

	let mut rng = Sampler::new(req.seed);
	let mut counts = VerdictCounts::default();
	let up_len = upstream.as_ref().map_or(0, |u| u.2.len());
	let mut break_pos: Vec<(f64, u32)> = vec![(0.0, 0); plan.len() + up_len];
	for _ in 0..req.samples {
		let mut pos = Vec::with_capacity(plan.len() + up_len);
		let mut inputs = req.inputs.clone();
		for (input, r) in &plan {
			let u = rng.next_f64();
			let x = crate::rng::triangular_inverse(u, r.low, r.likely, r.high);
			pos.push(if r.is_spread() { u } else { 0.5 });
			inputs.set(&input.key, x);
		}
		if let Some((up, up_spec, up_plan, _)) = &upstream {
			// Fly the upstream instrument first, and make this sample agree with it: every
			// input the two share takes the upstream draw, and every upstream result that is
			// an input here is carried forward. Values the claim fixes stay fixed.
			let mut up_inputs = up.inputs.clone();
			for (input, r) in up_plan {
				let u = rng.next_f64();
				up_inputs.set(
					&input.key,
					crate::rng::triangular_inverse(u, r.low, r.likely, r.high),
				);
				pos.push(if r.is_spread() { u } else { 0.5 });
			}
			let Ok(flown) = evaluate_with(up_spec, &up_inputs) else {
				counts.invalid += 1;
				continue;
			};
			if flown.fact("reached_orbit").is_some_and(|f| f.value < 0.5) {
				counts.upstream_failed += 1;
				continue;
			}
			let resolved_up = &flown.inputs;
			for i in &spec.inputs {
				if req.inputs.get(&i.key).is_some() {
					continue;
				}
				if let Some(f) = flown.fact(&i.key) {
					inputs.set(&i.key, f.value);
				} else if let Some(v) = resolved_up.get(&i.key) {
					inputs.set(&i.key, v);
				}
			}
		}
		match evaluate_with(&spec, &inputs) {
			Ok(f) => {
				match f.verdict {
					Verdict::Holds => counts.holds += 1,
					Verdict::Strained => counts.strained += 1,
					Verdict::CantTell => counts.cant_tell += 1,
					Verdict::Breaks => {
						counts.breaks += 1;
						for (slot, p) in break_pos.iter_mut().zip(&pos) {
							slot.0 += p;
							slot.1 += 1;
						}
					}
				}
			}
			Err(_) => counts.invalid += 1,
		}
	}
	let judged = counts.holds + counts.strained + counts.breaks;
	let share = |n: u32| (judged > 0).then(|| f64::from(n) / f64::from(judged));
	let share_holding = share(counts.holds + counts.strained);
	let share_comfortable = share(counts.holds);
	let all_plan: Vec<(&InputSpec, Span)> = plan
		.iter()
		.copied()
		.chain(upstream.iter().flat_map(|u| u.2.iter().copied()))
		.collect();
	let varied: Vec<VariedInput> = all_plan
		.iter()
		.zip(&break_pos)
		.map(|((input, range), (sum, n))| {
			VariedInput {
				key: input.key.clone(),
				label: input.label.clone(),
				range: *range,
				percentile_when_breaking: (*n >= 5).then(|| sum / f64::from(*n)),
			}
		})
		.collect();
	let held_fixed: Vec<String> = req
		.inputs
		.0
		.keys()
		.filter(|k| !keys.contains(*k))
		.cloned()
		.collect();
	let set_aside = counts.upstream_failed;
	let summary = match share_holding {
		None => "None of the sampled combinations could be judged.".to_owned(),
		Some(s) => {
			let mut text = format!(
				"{} of the {judged} sampled combinations of plausible values leave the check standing ({} with room to spare).",
				pct(s),
				pct(share_comfortable.unwrap_or(0.0)),
			);
			if counts.cant_tell > 0 {
				text.push_str(&format!(
					" A further {} could not be separated by the model within its own error and are not counted either way.",
					counts.cant_tell
				));
			}
			if set_aside > 0 {
				text.push_str(&format!(
					" {set_aside} were set aside because the upstream flight did not reach its goal."
				));
			}
			text.push_str(
				" This is how much room the physics leaves, not the chance the event happened.",
			);
			text
		}
	};
	Ok(Robustness {
		instrument: req.instrument,
		seed: req.seed,
		samples: req.samples,
		counts,
		share_of_samples_holding: share_holding,
		share_of_samples_holding_comfortably: share_comfortable,
		varied,
		held_fixed,
		meaning: ROBUSTNESS_MEANING.to_owned(),
		summary,
	})
}
