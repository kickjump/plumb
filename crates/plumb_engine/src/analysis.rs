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

/// How one side of the range was searched, so that "no crossing" is never read as "none exists".
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SearchCoverage {
	/// True when the instrument's boundary was solved exactly, so the whole side was covered and
	/// no change can have been missed. False when the side was scanned and then bisected.
	pub exact: bool,
	/// How many values were tried on this side (zero when solved exactly).
	pub probes: u32,
	/// The widest gap between two neighbouring values that the instrument judged (SI; zero when
	/// solved exactly): a value it refused does not count, so the gap runs across it. When a
	/// crossing was found, only the gaps before it count. A change that happens only inside a stretch
	/// narrower than this could be missed.
	pub resolution: f64,
}

/// A [`BreakPoint`] together with how each side of the range was searched.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BreakSearch {
	/// The answer.
	pub break_point: BreakPoint,
	/// How the side below the starting value was searched.
	pub below: SearchCoverage,
	/// How the side above the starting value was searched.
	pub above: SearchCoverage,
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
/// Where an instrument's boundary can be solved exactly (see
/// [`crate::instrument::exact_change_points`]) the answer is exact. Otherwise the search scans from
/// the starting value to each end of the input's hard physical range (96 steps, denser near the
/// start), then narrows the first change it meets by bisection. A scan can miss a change that
/// happens only between two probes, so the answer says how far apart the probes were
/// ([`SearchCoverage`]), and "no crossing" means "none found at that resolution"; when a crossing is
/// found, the sentence says how far apart the values tried before it were. Values for which the
/// instrument reports an error (an impossible combination) are skipped, and the resolution counts
/// the gap across them. An input that only takes whole numbers is tried, and bisected, at whole
/// numbers only, so its crossing is a whole number.
///
/// # Errors
///
/// Returns [`EngineError`] if the key is not an input of the instrument, the base inputs are
/// invalid, or the reported value is not a finite number.
pub fn break_point(req: &BreakPointRequest) -> Result<BreakPoint> {
	break_point_search(req).map(|s| s.break_point)
}

/// Like [`break_point`], and also says how each side was searched ([`SearchCoverage`]): exactly,
/// or by a scan whose widest gap between probes is the resolution. The sentence in
/// [`BreakPoint::summary`] already says "at this resolution" when a scan found nothing; this gives
/// the numbers behind it.
///
/// # Errors
///
/// As for [`break_point`].
pub fn break_point_search(req: &BreakPointRequest) -> Result<BreakSearch> {
	if req.reported.is_some_and(|r| !r.is_finite()) {
		return Err(EngineError::NotFinite {
			key: "reported".to_owned(),
		});
	}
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

	let exact_points =
		crate::instrument::exact_change_points(req.instrument, &req.key, &base_finding.inputs);
	let whole = input.whole;
	let search = |bound: f64| -> (Option<(f64, f64, Verdict)>, SearchCoverage) {
		if bound == start {
			return (
				None,
				SearchCoverage {
					exact: false,
					probes: 0,
					resolution: 0.0,
				},
			);
		}
		if let Some(points) = &exact_points {
			return (
				exact_search(start, bound, points, &eval, &changed),
				SearchCoverage {
					exact: true,
					probes: 0,
					resolution: 0.0,
				},
			);
		}
		let point_at = |i: u32| {
			let f = f64::from(i) / f64::from(SCAN_STEPS);
			let x = if i == SCAN_STEPS {
				bound
			} else {
				start + (bound - start) * f * f
			};
			// A dial that only takes whole numbers is only tried at whole numbers.
			if whole { x.round() } else { x }
		};
		// The resolution is the widest gap between two neighbouring values that were actually
		// judged: a probe the instrument refused is no evidence either way, so the gap runs on past
		// it. When a crossing is found it is the widest gap before it, the size of a band nearer the
		// start that the scan could have stepped over.
		let mut probes = 0;
		let mut resolution: f64 = 0.0;
		let mut last_judged = start;
		let mut last_same = start;
		let mut last_tried = start;
		for i in 1..=SCAN_STEPS {
			let x = point_at(i);
			if x == last_tried {
				continue;
			}
			last_tried = x;
			probes += 1;
			let Some(v) = eval(x) else { continue };
			resolution = resolution.max((x - last_judged).abs());
			last_judged = x;
			if changed(v) {
				let (mut same, mut diff, mut v_diff) = (last_same, x, v);
				for _ in 0..BISECT_STEPS {
					let mid = if whole {
						if (diff - same).abs() <= 1.0 {
							break;
						}
						(0.5 * (same + diff)).round()
					} else {
						0.5 * (same + diff)
					};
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
				return (
					Some((diff, same, v_diff)),
					SearchCoverage {
						exact: false,
						probes,
						resolution,
					},
				);
			}
			last_same = x;
		}
		resolution = resolution.max((bound - last_judged).abs());
		(
			None,
			SearchCoverage {
				exact: false,
				probes,
				resolution,
			},
		)
	};

	let make = |found: Option<(f64, f64, Verdict)>, direction: Direction| {
		found.map(|(value, before, verdict)| {
			// The edge that matters is the one the value is past, if it is past either; otherwise
			// the edge on its own side, with a negative distance meaning "inside".
			let (edge, beyond) = if value > plausible.high {
				(plausible.high, value - plausible.high)
			} else if value < plausible.low || direction == Direction::Below {
				(plausible.low, plausible.low - value)
			} else {
				(plausible.high, value - plausible.high)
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
				outside_plausible: value < plausible.low || value > plausible.high,
			}
		})
	};
	let (found_below, below_search) = search(input.hard.min);
	let (found_above, above_search) = search(input.hard.max);
	let below = make(found_below, Direction::Below);
	let above = make(found_above, Direction::Above);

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
	bp.summary = break_summary(&bp, input, (below_search, above_search));
	Ok(BreakSearch {
		break_point: bp,
		below: below_search,
		above: above_search,
	})
}

/// Walk from `from` toward `toward` in ever larger steps (a billionth of the way first) until
/// `ok` holds, and return that value. Used to land on the right side of a boundary that was
/// solved exactly, where floating-point rounding decides which side the boundary value itself is on.
fn nudge(
	from: f64,
	toward: f64,
	ok: &dyn Fn(f64) -> Option<Verdict>,
	want: &dyn Fn(Verdict) -> bool,
) -> Option<(f64, Verdict)> {
	let span = toward - from;
	let mut frac = 0.0;
	for step in 0..18 {
		let x = from + span * frac;
		if let Some(v) = ok(x).filter(|v| want(*v)) {
			return Some((x, v));
		}
		frac = if step == 0 { 1e-15 } else { frac * 10.0 };
	}
	let x = from + 0.5 * span;
	ok(x).filter(|v| want(*v)).map(|v| (x, v))
}

/// The nearest change of verdict between `start` and `bound`, given every value at which the
/// instrument's verdict can change (`points`, from [`crate::instrument::exact_change_points`]).
/// The verdict is constant between two neighbouring such values, so testing one value in each
/// stretch covers the whole side: nothing can be missed.
fn exact_search(
	start: f64,
	bound: f64,
	points: &[f64],
	eval: &dyn Fn(f64) -> Option<Verdict>,
	changed: &dyn Fn(Verdict) -> bool,
) -> Option<(f64, f64, Verdict)> {
	let (lo, hi) = if bound > start {
		(start, bound)
	} else {
		(bound, start)
	};
	let mut edges: Vec<f64> = points
		.iter()
		.copied()
		.filter(|p| p.is_finite() && *p > lo && *p < hi)
		.collect();
	edges.push(start);
	edges.push(bound);
	edges.sort_by(f64::total_cmp);
	edges.dedup();
	if bound < start {
		edges.reverse();
	}
	for pair in edges.windows(2) {
		let (from, to) = (pair[0], pair[1]);
		let Some(mid_verdict) = eval(0.5 * (from + to)) else {
			continue;
		};
		if !changed(mid_verdict) {
			// A sentinel input such as a zero sound delay can change the verdict at the
			// boundary itself, while the adjoining open interval has a constant verdict.
			if let Some(verdict) = eval(to).filter(|&v| changed(v)) {
				let (before, _) = nudge(to, from, eval, &|v| !changed(v))?;
				return Some((to, before, verdict));
			}
			continue;
		}
		let (value, verdict) = nudge(from, to, eval, changed)?;
		let before = if from == start {
			start
		} else {
			let prior = edges
				.iter()
				.copied()
				.rev()
				.find(|e| if bound > start { *e < from } else { *e > from })
				.unwrap_or(start);
			nudge(from, prior, eval, &|v| !changed(v)).map_or(start, |(x, _)| x)
		};
		return Some((value, before, verdict));
	}
	None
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

fn break_summary(
	bp: &BreakPoint,
	input: &InputSpec,
	(below_search, above_search): (SearchCoverage, SearchCoverage),
) -> String {
	let label = &bp.label;
	let phrase = goal_phrase(bp.goal, bp.already_met);
	let Some(dir) = bp.nearest else {
		let range = format!(
			"{} to {}",
			input.show(input.hard.min),
			input.show(input.hard.max)
		);
		if below_search.exact && above_search.exact {
			return format!(
				"No value of \"{label}\" anywhere in its physically possible range ({range}) makes the check {phrase}: the boundary was solved exactly, so this input alone cannot move the verdict that way."
			);
		}
		let gap = below_search.resolution.max(above_search.resolution);
		return format!(
			"No value of \"{label}\" was found, between {range}, that makes the check {phrase}, at this resolution: values were tried at most {} apart, so a change over a narrower stretch than that could have been missed.",
			input.show(gap)
		);
	};
	let c = match dir {
		Direction::Below => bp.below.as_ref(),
		Direction::Above => bp.above.as_ref(),
	};
	let Some(c) = c else { return String::new() };
	let coverage = match dir {
		Direction::Below => below_search,
		Direction::Above => above_search,
	};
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
	if c.outside_plausible {
		let (edge_name, side) = if c.value > bp.plausible.high {
			("highest", "above")
		} else {
			("lowest", "below")
		};
		let by = c.beyond_plausible_edge_fraction.map_or_else(
			|| input.show(c.beyond_plausible_edge.abs()),
			|f| pct(f.abs()),
		);
		s.push_str(&format!(
			", and {by} {side} the {edge_name} plausible value ({}), so reality would have to be pushed outside what is plausible",
			input.show(c.plausible_edge)
		));
	} else {
		let edge_name = if dir == Direction::Below {
			"lowest"
		} else {
			"highest"
		};
		s.push_str(&format!(
			", which is inside the plausible range (the {edge_name} plausible value is {}), so ordinary uncertainty could do it",
			input.show(c.plausible_edge)
		));
	}
	s.push('.');
	if !coverage.exact && coverage.resolution > 0.0 && !(input.whole && coverage.resolution <= 1.0)
	{
		s.push_str(&format!(
			" This is the nearest change the search found: it tried values up to {} apart on the way, so a change confined to a narrower stretch nearer the start could have been missed.",
			input.show(coverage.resolution)
		));
	}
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
	/// Groups of inputs that come from one physical event and so move together: for example the
	/// distance to a sound and the delay before it is heard. Every input in a group is drawn at the
	/// same percentile of its own range in each sample (one shared random draw), instead of
	/// independently. Each group needs at least two inputs, each of which must be varied, and an
	/// input may be in only one group. Inputs of the upstream flight are always drawn independently.
	#[serde(default)]
	pub together: Vec<Vec<String>>,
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
	/// Absent when no sample could be judged. The denominator leaves out the samples that were
	/// invalid or set aside; `share_of_all_samples_holding` counts them.
	pub share_of_samples_holding: Option<f64>,
	/// Share of **all** samples drawn under which the check stands, 0 to 1: invalid, undecidable
	/// and set-aside draws count against it, so no draw is hidden from the denominator.
	pub share_of_all_samples_holding: f64,
	/// Share of judged samples under which the check holds with room to spare.
	pub share_of_samples_holding_comfortably: Option<f64>,
	/// The inputs that were sampled.
	pub varied: Vec<VariedInput>,
	/// The inputs held fixed because the request fixed them.
	pub held_fixed: Vec<String>,
	/// The inputs nobody fixed and nobody varied, which therefore sat at their default value in
	/// every sample.
	pub held_at_default: Vec<String>,
	/// The groups of inputs that were drawn together (see [`RobustnessRequest::together`]).
	pub varied_together: Vec<Vec<String>>,
	/// What the number means and does not mean. Show it next to the number.
	pub meaning: String,
	/// One plain sentence.
	pub summary: String,
}

/// What a robustness number means; carried in every [`Robustness`].
pub const ROBUSTNESS_MEANING: &str = "This is the share of sampled combinations of plausible input values under which the check still stands. It shows how much room the physics leaves. It is not the probability that the event happened.";

/// The inputs sampled, the keys they come from, and the inputs whose replacement range has no
/// spread. A range with no spread (as a vehicle preset gives for its launch site) is not a
/// distribution but a value, so it is applied as a fixed value and not drawn, unless the request
/// names the input in `vary`.
type SamplingPlan<'a> = (
	Vec<(&'a InputSpec, Span)>,
	BTreeSet<String>,
	Vec<(String, f64)>,
);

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
	let mut constants: Vec<(String, f64)> = Vec::new();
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
		if !range.is_spread() && !vary.is_some_and(|v| v.contains(key)) {
			constants.push((key.clone(), range.likely));
		} else {
			plan.push((input, range));
		}
	}
	Ok((plan, keys, constants))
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
	let (plan, keys, constants) =
		sampling_plan(&spec, &req.inputs, req.vary.as_ref(), &req.ranges)?;
	let mut group_of: Vec<Option<usize>> = vec![None; plan.len()];
	for (g, group) in req.together.iter().enumerate() {
		if group.len() < 2 {
			return Err(EngineError::invalid_request(
				"each group of inputs that vary together needs at least two inputs",
			));
		}
		for key in group {
			let Some(at) = plan.iter().position(|(input, _)| &input.key == key) else {
				return Err(EngineError::invalid_request(format!(
					"\"{key}\" is in a group of inputs that vary together, but it is not one of the inputs being varied"
				)));
			};
			if group_of[at].is_some() {
				return Err(EngineError::invalid_request(format!(
					"\"{key}\" is in more than one group of inputs that vary together"
				)));
			}
			group_of[at] = Some(g);
		}
	}
	let up_spec = req.upstream.as_ref().map(|u| describe(u.instrument));
	let upstream = match (&req.upstream, &up_spec) {
		(Some(up), Some(up_spec)) => {
			let (up_plan, up_keys, up_constants) =
				sampling_plan(up_spec, &up.inputs, up.vary.as_ref(), &up.ranges)?;
			evaluate_with(up_spec, &up.inputs)
				.map(|_| ())
				.or_else(|e| {
					match e {
						EngineError::Inconsistent { .. } => Ok(()),
						other => Err(other),
					}
				})?;
			Some((up, up_spec, up_plan, up_keys, up_constants))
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
		for (key, value) in &constants {
			inputs.set(key, *value);
		}
		let mut shared: Vec<Option<f64>> = vec![None; req.together.len()];
		for (at, (input, r)) in plan.iter().enumerate() {
			let u = match group_of[at] {
				Some(g) => *shared[g].get_or_insert_with(|| rng.next_f64()),
				None => rng.next_f64(),
			};
			let x = crate::rng::triangular_inverse(u, r.low, r.likely, r.high);
			pos.push(if r.is_spread() { u } else { 0.5 });
			inputs.set(&input.key, x);
		}
		if let Some((up, up_spec, up_plan, _, up_constants)) = &upstream {
			// Fly the upstream instrument first, and make this sample agree with it: every
			// input the two share takes the upstream draw, and every upstream result that is
			// an input here is carried forward. Values the claim fixes stay fixed.
			let mut up_inputs = up.inputs.clone();
			for (key, value) in up_constants {
				up_inputs.set(key, *value);
			}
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
	let held_at_default: Vec<String> = spec
		.inputs
		.iter()
		.filter(|i| !keys.contains(&i.key) && req.inputs.get(&i.key).is_none())
		.map(|i| i.key.clone())
		.collect();
	let share_all = f64::from(counts.holds + counts.strained) / f64::from(req.samples);
	let summary = robustness_summary(
		req,
		&counts,
		&SummaryParts {
			judged,
			share_holding,
			share_comfortable,
			share_all,
			varied: plan
				.iter()
				.map(|(i, _)| (i.key.as_str(), i.label.as_str()))
				.collect(),
			defaults: held_at_default.len(),
			upstream_varied: upstream.as_ref().map_or(0, |u| u.2.len()),
		},
	);
	Ok(Robustness {
		instrument: req.instrument,
		seed: req.seed,
		samples: req.samples,
		counts,
		share_of_samples_holding: share_holding,
		share_of_all_samples_holding: share_all,
		share_of_samples_holding_comfortably: share_comfortable,
		varied,
		held_fixed,
		held_at_default,
		varied_together: req.together.clone(),
		meaning: ROBUSTNESS_MEANING.to_owned(),
		summary,
	})
}

/// The numbers the summary of a robustness run is built from.
struct SummaryParts<'a> {
	judged: u32,
	share_holding: Option<f64>,
	share_comfortable: Option<f64>,
	share_all: f64,
	/// Key and label of each input varied.
	varied: Vec<(&'a str, &'a str)>,
	defaults: usize,
	upstream_varied: usize,
}

/// The plain sentence for a robustness run. It states the whole denominator (every draw, with
/// each kind of draw that is not counted as judged), how the inputs were drawn, and what stayed
/// fixed, so the headline share cannot be read without them.
fn robustness_summary(req: &RobustnessRequest, c: &VerdictCounts, p: &SummaryParts<'_>) -> String {
	let total = req.samples;
	let mut text = match p.share_holding {
		None => format!("None of the {total} sampled combinations could be judged."),
		Some(s) => {
			format!(
				"{} of the {} combinations that could be judged leave the check standing ({} with room to spare); counted over all {total} draws, that is {}.",
				pct(s),
				p.judged,
				pct(p.share_comfortable.unwrap_or(0.0)),
				pct(p.share_all),
			)
		}
	};
	text.push_str(&format!(
		" All {total} draws: {} held, {} were strained, {} broke",
		c.holds, c.strained, c.breaks
	));
	if c.cant_tell > 0 {
		text.push_str(&format!(
			", {} could not be separated by the model within its own error (not counted either way in the share of judged ones)",
			c.cant_tell
		));
	}
	if c.invalid > 0 {
		text.push_str(&format!(
			", {} were impossible combinations (values that cannot all be true at once) and are left out of the judged ones",
			c.invalid
		));
	}
	if c.upstream_failed > 0 {
		text.push_str(&format!(
			", {} were set aside because the upstream flight did not reach its goal",
			c.upstream_failed
		));
	}
	text.push('.');
	let alone: Vec<&str> = p
		.varied
		.iter()
		.filter(|(k, _)| !req.together.iter().flatten().any(|t| t == k))
		.map(|(_, label)| *label)
		.collect();
	let say = |names: &[&str]| {
		match names {
			[one] => format!("\"{one}\""),
			[a, b] => format!("\"{a}\" and \"{b}\""),
			many => {
				many.iter()
					.map(|n| format!("\"{n}\""))
					.collect::<Vec<_>>()
					.join(", ")
			}
		}
	};
	if p.varied.is_empty() && p.upstream_varied == 0 {
		text.push_str(" No input was varied, so every draw is the same.");
	} else {
		if alone.len() >= 2 || (!alone.is_empty() && !req.together.is_empty()) {
			text.push_str(&format!(
				" Assumption: {} {} each drawn independently of the other inputs, so a combination that could not happen together in one real event may be included.",
				say(&alone),
				if alone.len() == 1 { "was" } else { "were" }
			));
		} else if alone.len() == 1 {
			text.push_str(&format!(" Only {} was varied.", say(&alone)));
		}
		for group in &req.together {
			let names: Vec<&str> = group
				.iter()
				.map(|k| {
					p.varied
						.iter()
						.find(|(key, _)| key == k)
						.map_or(k.as_str(), |(_, label)| *label)
				})
				.collect();
			text.push_str(&format!(
				" Assumption: {} come from one event and were drawn together, each at the same point of its own range.",
				say(&names)
			));
		}
	}
	if p.defaults > 0 {
		text.push_str(&format!(
			" {} other inputs were held at their default values in every draw.",
			p.defaults
		));
	}
	text.push_str(" This is how much room the physics leaves, not the chance the event happened.");
	text
}
