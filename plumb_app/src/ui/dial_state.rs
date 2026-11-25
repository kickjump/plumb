//! The dial's logic, apart from how it is drawn.
//!
//! A dial lets anyone push one assumption and watch a claim respond. Its range and zones come
//! straight from an engine input ([`InputSpec`]): the track spans the input's **hard range**, the
//! **possible** zone is its **plausible range**, and the reported tick sits at its **reported**
//! value. Everything past the plausible range is **beyond**.
//!
//! [`DialState`] is a plain value. It holds the spec and the current value and answers every
//! question the drawing asks: which segment is in which zone, where the thumb sits, what the
//! status line says, and which presets to offer. Every method keeps the value inside the hard
//! range, so no tap, step or preset can ask the engine for a value it refuses.
//!
//! Values are in the engine's SI units. What people read is the input's display unit (megaNewtons
//! for newtons, degrees for radians), so the grid that taps and steps snap to is a round number
//! in that unit.

use std::fmt;

use plumb_engine::BreakPoint;
use plumb_engine::InputSpec;
use plumb_engine::Verdict;
use plumb_engine::analysis::Direction;

/// How many tappable segments the track has.
pub const SEGMENTS: usize = 24;

/// How many steps of the grid a full track holds, about. The step is the largest of 1, 2 and 5
/// times a power of ten that is no bigger than a fortieth of the range.
const STEPS_ACROSS: f64 = 40.0;

/// Which side of the plausible range a value is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zone {
	/// Inside the plausible range. Drawn 20 px tall.
	Possible,
	/// Outside it. Drawn 10 px tall, so the zones differ in shape as well as colour.
	Beyond,
}

/// Why an input cannot become a dial.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialError {
	/// A bound of the hard range is not a finite number, so there is no track to draw.
	NotFinite,
	/// The hard range is a single value or runs backwards.
	EmptyRange,
}

impl fmt::Display for DialError {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.write_str(match self {
			Self::NotFinite => "the input's hard range is not finite",
			Self::EmptyRange => "the input's hard range has no width",
		})
	}
}

impl std::error::Error for DialError {}

/// The engine's solved flip point, as the third preset.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flip {
	/// The nearest value, in SI units, that changes the claim.
	pub value: f64,
	/// The verdict there. It names the preset: Breaks here, Holds here.
	pub outcome: Verdict,
}

impl Flip {
	/// The flip point the engine found nearest the starting value, if there is one in range.
	#[must_use]
	pub fn from_break_point(point: &BreakPoint) -> Option<Self> {
		let crossing = match point.nearest {
			Some(Direction::Below) => point.below.as_ref(),
			Some(Direction::Above) => point.above.as_ref(),
			None => None,
		}
		.or(point.below.as_ref())
		.or(point.above.as_ref())?;
		Some(Self {
			value: crossing.value,
			outcome: crossing.verdict_there,
		})
	}
}

/// What a dial is: a label, a range, the zones and where to read it.
#[derive(Clone, Debug, PartialEq)]
pub struct DialSpec {
	/// The input's machine name.
	pub key: String,
	/// The name people read: "Thrust per engine".
	pub label: String,
	/// The smallest value, in SI units: the hard range's minimum.
	pub min: f64,
	/// The largest value, in SI units: the hard range's maximum.
	pub max: f64,
	/// The low edge of the possible zone, in SI units.
	pub possible_low: f64,
	/// The high edge of the possible zone, in SI units.
	pub possible_high: f64,
	/// What the claim reports, in SI units.
	pub reported: f64,
	/// The unit people read.
	pub unit: Unit,
	/// The grid steps and taps snap to, in the display unit.
	pub step: f64,
	/// What the status line calls the possible zone's edge: "Beyond the measured range".
	pub edge: String,
	/// The solved flip point, when the engine has one.
	pub flip: Option<Flip>,
}

/// How to show an SI value: `shown = si * scale + offset`, then the symbol.
#[derive(Clone, Debug, PartialEq)]
pub struct Unit {
	/// Multiply the SI value by this.
	pub scale: f64,
	/// Then add this.
	pub offset: f64,
	/// What follows the number. Empty for a bare count or ratio.
	pub symbol: String,
}

impl DialSpec {
	/// The dial for one engine input.
	///
	/// # Errors
	///
	/// [`DialError`] when the input's hard range is not a finite span.
	pub fn from_input(input: &InputSpec) -> Result<Self, DialError> {
		let (min, max) = (input.hard.min, input.hard.max);
		if !(min.is_finite() && max.is_finite()) {
			return Err(DialError::NotFinite);
		}
		if min >= max {
			return Err(DialError::EmptyRange);
		}
		let (scale, offset, symbol) = input.display.as_ref().map_or_else(
			|| (1.0, 0.0, input.unit.clone()),
			|display| (display.scale, display.offset, display.symbol.clone()),
		);
		let (scale, offset) = if scale.is_finite() && scale > 0.0 && offset.is_finite() {
			(scale, offset)
		} else {
			(1.0, 0.0)
		};
		let symbol = if symbol == "1" { String::new() } else { symbol };
		let unit = Unit {
			scale,
			offset,
			symbol,
		};
		let reported = input
			.reported
			.unwrap_or(input.plausible.likely)
			.clamp(min, max);
		let low = input.plausible.low.clamp(min, max);
		let high = input.plausible.high.clamp(low, max);
		let mut step = nice_step((max - min) * scale / STEPS_ACROSS);
		// A bare count moves a whole one at a time. The engine has no flag for a count, so a
		// plain-number input whose every bound is whole is one.
		let whole = |value: f64| value.fract() == 0.0;
		let counts = unit.symbol.is_empty()
			&& input.display.is_none()
			&& [
				min,
				max,
				input.plausible.low,
				input.plausible.high,
				reported,
			]
			.into_iter()
			.all(whole);
		if counts {
			step = step.max(1.0);
		}
		Ok(Self {
			key: input.key.clone(),
			label: input.label.clone(),
			min,
			max,
			possible_low: low,
			possible_high: high,
			reported,
			unit,
			step,
			edge: "measured range".to_owned(),
			flip: None,
		})
	}

	/// The same dial with a flip point.
	#[must_use]
	pub fn with_flip(mut self, flip: Option<Flip>) -> Self {
		self.flip = flip.filter(|flip| flip.value.is_finite());
		self
	}

	/// The same dial with another name for the edge of the possible zone.
	#[must_use]
	pub fn with_edge(mut self, edge: &str) -> Self {
		edge.clone_into(&mut self.edge);
		self
	}

	/// The same dial with a different grid, in the display unit.
	#[must_use]
	pub fn with_step(mut self, step: f64) -> Self {
		if step.is_finite() && step > 0.0 {
			self.step = step;
		}
		self
	}

	/// An SI value in the display unit.
	#[must_use]
	pub fn display(&self, si: f64) -> f64 {
		si * self.unit.scale + self.unit.offset
	}

	/// A display value in SI units.
	#[must_use]
	pub fn from_display(&self, shown: f64) -> f64 {
		(shown - self.unit.offset) / self.unit.scale
	}

	/// How many decimals the grid needs to read exactly.
	#[must_use]
	pub fn decimals(&self) -> usize {
		(-self.step.log10()).ceil().clamp(0.0, 4.0) as usize
	}

	/// An SI value as people read it: "2.3 MN", "5,000 t", "−12 °C".
	#[must_use]
	pub fn format(&self, si: f64) -> String {
		let number = format_number(self.display(si), self.decimals());
		if self.unit.symbol.is_empty() {
			number
		} else {
			format!("{number} {}", self.unit.symbol)
		}
	}

	/// The zone of an SI value.
	#[must_use]
	pub fn zone(&self, si: f64) -> Zone {
		let slack = (self.max - self.min) * 1e-9;
		if si >= self.possible_low - slack && si <= self.possible_high + slack {
			Zone::Possible
		} else {
			Zone::Beyond
		}
	}

	fn clamp(&self, si: f64) -> f64 {
		if si.is_nan() {
			self.reported
		} else {
			si.clamp(self.min, self.max)
		}
	}

	/// The nearest grid line to an SI value, kept inside the range. The grid is the multiples of
	/// the step in the display unit, so a tap lands on a round number.
	fn snap(&self, si: f64) -> f64 {
		let shown = (self.display(si) / self.step).round() * self.step;
		self.clamp(self.from_display(shown))
	}

	/// The grid line one step from `si`, in the direction of `steps`' sign.
	fn step_from(&self, si: f64, steps: i32) -> f64 {
		let position = self.display(si) / self.step;
		let on_grid = (position - position.round()).abs() < 1e-6;
		let target = match (steps.signum(), on_grid) {
			(1, true) => position.round() + f64::from(steps),
			(1, false) => position.ceil() + f64::from(steps - 1),
			(-1, true) => position.round() + f64::from(steps),
			(-1, false) => position.floor() + f64::from(steps + 1),
			_ => position,
		};
		self.clamp(self.from_display(target * self.step))
	}

	/// The centre of segment `index` (0 is the lowest), in SI units.
	#[must_use]
	pub fn segment_centre(&self, index: usize) -> f64 {
		let index = index.min(SEGMENTS - 1);
		self.min + (index as f64 + 0.5) * (self.max - self.min) / SEGMENTS as f64
	}

	/// Where a value sits along the track, from 0 (the minimum) to 1 (the maximum).
	#[must_use]
	pub fn fraction(&self, si: f64) -> f64 {
		((si - self.min) / (self.max - self.min)).clamp(0.0, 1.0)
	}

	/// Whether two values are the same to the precision the dial can show.
	fn same(&self, a: f64, b: f64) -> bool {
		(a - b).abs() <= (self.max - self.min) * 1e-9
	}
}

/// One tappable segment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Segment {
	/// 0 is the lowest.
	pub index: usize,
	/// The value tapping it sets, in SI units, before snapping to the grid.
	pub centre: f64,
	/// Its zone.
	pub zone: Zone,
}

/// Which preset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresetKind {
	/// Back to what the claim reports.
	Reported,
	/// The edge of the possible zone, on the side the claim flips.
	Limit,
	/// The nearest value that changes the claim, as solved by the engine.
	Flip,
}

/// A preset pill.
#[derive(Clone, Debug, PartialEq)]
pub struct Preset {
	/// Which preset.
	pub kind: PresetKind,
	/// Its label: Reported, Limit, Breaks here, Holds here.
	pub label: String,
	/// What it sets, in SI units.
	pub value: f64,
	/// Whether the dial is at that value now.
	pub active: bool,
}

/// What the status line under the value says.
#[derive(Clone, Debug, PartialEq)]
pub enum Status {
	/// The value is what the claim reports.
	AsReported,
	/// The value moved from what the claim reports. Carries the signed difference as text.
	Moved(String),
	/// The value is past the possible zone. Carries the zone's edge.
	Beyond(String),
}

impl Status {
	/// The line as written: "As reported", "+20 km/h from reported", or "Beyond the measured
	/// range".
	#[must_use]
	pub fn text(&self) -> String {
		match self {
			Self::AsReported => "As reported".to_owned(),
			Self::Moved(delta) => format!("{delta} from reported"),
			Self::Beyond(edge) => format!("Beyond the {edge}"),
		}
	}

	/// Whether the line is in the Breaks colour.
	#[must_use]
	pub const fn is_beyond(&self) -> bool {
		matches!(self, Self::Beyond(_))
	}
}

/// A dial and its current value.
#[derive(Clone, Debug, PartialEq)]
pub struct DialState {
	spec: DialSpec,
	value: f64,
}

impl DialState {
	/// A dial at its reported value.
	#[must_use]
	pub fn new(spec: DialSpec) -> Self {
		let value = spec.reported;
		Self { spec, value }
	}

	/// The dial for one engine input, at its reported value.
	///
	/// # Errors
	///
	/// [`DialError`] when the input's hard range is not a finite span.
	pub fn from_input(input: &InputSpec) -> Result<Self, DialError> {
		DialSpec::from_input(input).map(Self::new)
	}

	/// What the dial is.
	#[must_use]
	pub const fn spec(&self) -> &DialSpec {
		&self.spec
	}

	/// The current value, in SI units. Always inside the hard range.
	#[must_use]
	pub const fn value(&self) -> f64 {
		self.value
	}

	/// The current value as people read it.
	#[must_use]
	pub fn value_text(&self) -> String {
		self.preset_text(self.value)
	}

	/// Displays the exact value a preset applies, including a crossing between grid lines.
	#[must_use]
	pub fn preset_text(&self, value: f64) -> String {
		if self.spec.same(value, self.spec.snap(value)) || self.spec.same(value, self.spec.reported)
		{
			self.spec.format(value)
		} else {
			let shown = self.spec.display(value);
			if self.spec.unit.symbol.is_empty() {
				shown.to_string()
			} else {
				format!("{shown} {}", self.spec.unit.symbol)
			}
		}
	}

	/// Sets the value, kept inside the hard range, without snapping. Returns whether it changed.
	pub fn set(&mut self, si: f64) -> bool {
		self.replace(self.spec.clamp(si))
	}

	/// Sets the value to the nearest grid line. Returns whether it changed.
	pub fn set_snapped(&mut self, si: f64) -> bool {
		self.replace(self.spec.snap(si))
	}

	fn replace(&mut self, next: f64) -> bool {
		let changed = !self.spec.same(self.value, next);
		self.value = next;
		changed
	}

	/// The value tapping segment `index` sets: its centre, on the grid.
	#[must_use]
	pub fn segment_value(&self, index: usize) -> f64 {
		self.spec.snap(self.spec.segment_centre(index))
	}

	/// Taps segment `index`: sets the value to the centre of that segment, on the grid.
	pub fn tap_segment(&mut self, index: usize) -> bool {
		self.set_snapped(self.spec.segment_centre(index))
	}

	/// Moves `steps` grid lines up (positive) or down (negative), stopping at the hard range.
	/// From a value between grid lines, one step lands on the next line in that direction.
	pub fn nudge(&mut self, steps: i32) -> bool {
		if steps == 0 {
			return false;
		}
		self.replace(self.spec.step_from(self.value, steps))
	}

	/// Applies a preset's value exactly.
	pub fn apply(&mut self, kind: PresetKind) -> bool {
		let target = match kind {
			PresetKind::Reported => Some(self.spec.reported),
			PresetKind::Limit => Some(self.limit()),
			PresetKind::Flip => self.spec.flip.map(|flip| flip.value),
		};
		target.is_some_and(|value| self.set(value))
	}

	/// Back to what the claim reports.
	pub fn reset(&mut self) -> bool {
		self.apply(PresetKind::Reported)
	}

	/// The edge of the possible zone on the side the claim flips: the low edge when the flip
	/// point is below the reported value, otherwise the high edge.
	///
	/// The side is judged from the reported value, not the current one, so the pill does not
	/// jump to the other edge as the value passes the flip point.
	#[must_use]
	pub fn limit(&self) -> f64 {
		match self.spec.flip {
			Some(flip) if flip.value < self.spec.reported => self.spec.possible_low,
			_ => self.spec.possible_high,
		}
	}

	/// Applies a searched crossing, widening the display if it lies past the current ends.
	pub fn set_preset_value(&mut self, value: f64) {
		self.spec.min = self.spec.min.min(value);
		self.spec.max = self.spec.max.max(value);
		self.set(value);
	}

	/// The 24 segments, lowest first.
	#[must_use]
	pub fn segments(&self) -> [Segment; SEGMENTS] {
		std::array::from_fn(|index| {
			let centre = self.spec.segment_centre(index);
			Segment {
				index,
				centre,
				zone: self.spec.zone(centre),
			}
		})
	}

	/// The presets to offer: Reported, Limit, and Breaks here or Holds here when the engine
	/// solved a flip point.
	#[must_use]
	pub fn presets(&self) -> Vec<Preset> {
		let preset = |kind, label: &str, value: f64| {
			Preset {
				kind,
				label: label.to_owned(),
				value,
				active: self.spec.same(self.value, value),
			}
		};
		let mut presets = vec![
			preset(PresetKind::Reported, "Reported", self.spec.reported),
			preset(PresetKind::Limit, "Limit", self.limit()),
		];
		if let Some(flip) = self.spec.flip {
			let label = format!("{} here", flip.outcome.label());
			presets.push(preset(PresetKind::Flip, &label, flip.value));
		}
		presets
	}

	/// Where the thumb sits along the track, from 0 to 1.
	#[must_use]
	pub fn thumb(&self) -> f64 {
		self.spec.fraction(self.value)
	}

	/// Where the reported tick sits along the track, from 0 to 1.
	#[must_use]
	pub fn reported_tick(&self) -> f64 {
		self.spec.fraction(self.spec.reported)
	}

	/// Which zone the value is in.
	#[must_use]
	pub fn zone(&self) -> Zone {
		self.spec.zone(self.value)
	}

	/// Whether the value differs from what the claim reports.
	#[must_use]
	pub fn is_moved(&self) -> bool {
		!self.spec.same(self.value, self.spec.reported)
	}

	/// The status line under the value.
	#[must_use]
	pub fn status(&self) -> Status {
		if self.zone() == Zone::Beyond {
			return Status::Beyond(self.spec.edge.clone());
		}
		if !self.is_moved() {
			return Status::AsReported;
		}
		let change = self.spec.display(self.value) - self.spec.display(self.spec.reported);
		let sign = if change < 0.0 { '−' } else { '+' };
		let amount = format_number(change.abs(), self.spec.decimals());
		let unit = if self.spec.unit.symbol.is_empty() {
			String::new()
		} else {
			format!(" {}", self.spec.unit.symbol)
		};
		Status::Moved(format!("{sign}{amount}{unit}"))
	}
}

/// The largest of 1, 2 and 5 times a power of ten that is at most `target`.
fn nice_step(target: f64) -> f64 {
	if !(target.is_finite() && target > 0.0) {
		return 1.0;
	}
	let magnitude = 10f64.powf(target.log10().floor());
	let ratio = target / magnitude;
	let factor = if ratio >= 5.0 {
		5.0
	} else if ratio >= 2.0 {
		2.0
	} else {
		1.0
	};
	factor * magnitude
}

/// A number with `decimals` places and a thousands separator, and a true minus sign.
///
/// No locale is read, so the same value reads the same on every platform.
#[must_use]
pub fn format_number(value: f64, decimals: usize) -> String {
	let text = format!("{:.decimals$}", value.abs());
	let (whole, fraction) = text
		.split_once('.')
		.map_or((text.as_str(), ""), |(w, f)| (w, f));
	let mut grouped = String::new();
	for (index, digit) in whole.chars().enumerate() {
		if index > 0 && (whole.len() - index) % 3 == 0 {
			grouped.push(',');
		}
		grouped.push(digit);
	}
	if !fraction.is_empty() {
		grouped.push('.');
		grouped.push_str(fraction);
	}
	let rounds_to_zero = grouped.chars().all(|c| matches!(c, '0' | '.' | ','));
	if value < 0.0 && !rounds_to_zero {
		format!("−{grouped}")
	} else {
		grouped
	}
}

#[cfg(test)]
mod tests {
	use plumb_engine::unit::Unit as EngineUnit;

	use super::*;

	fn near(a: f64, b: f64) -> bool {
		(a - b).abs() <= 1e-6 * b.abs().max(1.0)
	}

	/// Thrust per engine in newtons, shown in meganewtons: hard 1 to 3 MN, plausible 1.8 to
	/// 2.6 MN, reported 2.3 MN.
	fn thrust() -> InputSpec {
		let mut input = InputSpec::quantity(
			"thrust",
			"Thrust per engine",
			EngineUnit::MegaNewton,
			(1.0e6, 3.0e6),
			(1.8e6, 2.3e6, 2.6e6),
		);
		input.reported = Some(2.3e6);
		input
	}

	/// A count with no unit: 20 to 36 engines, plausible 31 to 33, reported 33.
	fn engines() -> InputSpec {
		let mut input = InputSpec::quantity(
			"engines",
			"Engines running",
			EngineUnit::Count,
			(20.0, 36.0),
			(31.0, 33.0, 33.0),
		);
		input.reported = Some(33.0);
		input
	}

	fn dial(input: &InputSpec) -> DialState {
		DialState::from_input(input).expect("the input has a finite range")
	}

	#[test]
	fn the_range_and_zones_come_from_the_engine_input() {
		let state = dial(&thrust());
		let spec = state.spec();
		assert!(near(spec.min, 1.0e6) && near(spec.max, 3.0e6));
		assert!(near(spec.possible_low, 1.8e6) && near(spec.possible_high, 2.6e6));
		assert!(near(spec.reported, 2.3e6));
		assert!(
			near(state.value(), 2.3e6),
			"a dial starts at the reported value"
		);
		assert_eq!(spec.label, "Thrust per engine");
		assert_eq!(state.value_text(), "2.30 MN");
	}

	#[test]
	fn a_missing_reported_value_falls_back_to_the_most_likely() {
		let mut input = thrust();
		input.reported = None;
		assert!(near(dial(&input).value(), 2.3e6));
	}

	#[test]
	fn the_zones_are_possible_inside_the_plausible_range_and_beyond_outside() {
		let state = dial(&thrust());
		let segments = state.segments();
		assert_eq!(segments.len(), 24);
		// 24 segments of 83,333 N across 1 to 3 MN: segment 0 is centred at 1.042 MN.
		assert!(near(segments[0].centre, 1.0e6 + 41_666.666_666));
		assert_eq!(segments[0].zone, Zone::Beyond);
		assert_eq!(segments[23].zone, Zone::Beyond);
		for segment in segments {
			let inside = (1.8e6..=2.6e6).contains(&segment.centre);
			assert_eq!(
				segment.zone == Zone::Possible,
				inside,
				"segment {}",
				segment.index
			);
		}
		// Segments 10 to 18 hold 1.8 to 2.6 MN, so exactly nine segments are possible.
		let possible = segments.iter().filter(|s| s.zone == Zone::Possible).count();
		assert_eq!(possible, 9);
	}

	#[test]
	fn tapping_a_segment_sets_its_centre_on_the_grid() {
		let mut state = dial(&thrust());
		// The grid is 0.05 MN: a fortieth of 2 MN.
		assert!(near(state.spec().step, 0.05));
		assert!(state.tap_segment(0));
		assert!(near(state.value(), 1.05e6), "{}", state.value());
		assert!(state.tap_segment(23));
		assert!(near(state.value(), 2.95e6), "{}", state.value());
		assert!(state.tap_segment(12));
		// Segment 12 is centred at 2.0417 MN, and the nearest grid line is 2.05.
		assert!(near(state.value(), 2.05e6), "{}", state.value());
		assert!(
			!state.tap_segment(12),
			"tapping where it already is changes nothing"
		);
	}

	#[test]
	fn every_segment_lands_inside_the_hard_range() {
		let mut state = dial(&engines());
		for index in 0..SEGMENTS {
			state.tap_segment(index);
			assert!((20.0..=36.0).contains(&state.value()), "segment {index}");
			assert!(
				(state.value() - state.value().round()).abs() < 1e-9,
				"whole engines"
			);
		}
	}

	#[test]
	fn the_steppers_move_one_grid_line_and_clamp_at_the_ends() {
		let mut state = dial(&engines());
		assert!(near(state.spec().step, 1.0), "a count moves one at a time");
		assert_eq!(state.value_text(), "33");
		let start = state.value();
		assert!(state.nudge(1));
		assert!(state.value() > start);
		assert!(state.nudge(-1));
		assert!(near(state.value(), start));
		// Walk to either end: the value stops there and the stepper stops changing it.
		for _ in 0..200 {
			state.nudge(1);
		}
		assert!(near(state.value(), 36.0));
		assert!(!state.nudge(1), "already at the maximum");
		for _ in 0..200 {
			state.nudge(-1);
		}
		assert!(near(state.value(), 20.0));
		assert!(!state.nudge(-1), "already at the minimum");
		assert!(!state.nudge(0));
	}

	#[test]
	fn a_step_from_between_grid_lines_lands_on_the_next_line() {
		let mut state = dial(&thrust());
		state.set(2.31e6);
		assert!(state.nudge(1));
		assert!(near(state.value(), 2.35e6), "{}", state.value());
		state.set(2.31e6);
		assert!(state.nudge(-1));
		assert!(near(state.value(), 2.30e6), "{}", state.value());
	}

	#[test]
	fn the_reported_preset_returns_to_the_reported_value_exactly() {
		let mut state = dial(&thrust());
		state.tap_segment(2);
		assert!(state.is_moved());
		assert!(state.apply(PresetKind::Reported));
		assert!(near(state.value(), 2.3e6));
		assert!(!state.is_moved());
		assert!(
			!state.reset(),
			"reset at the reported value changes nothing"
		);
	}

	#[test]
	fn the_limit_preset_is_the_edge_of_the_possible_zone_on_the_flip_side() {
		let mut state = DialState::new(dial(&thrust()).spec().clone().with_flip(Some(Flip {
			value: 1.0e6,
			outcome: Verdict::Breaks,
		})));
		// The flip is below, so the limit is the low edge.
		assert!(near(state.limit(), 1.8e6));
		assert!(state.apply(PresetKind::Limit));
		assert!(near(state.value(), 1.8e6));
		assert_eq!(
			state.zone(),
			Zone::Possible,
			"the edge itself is still possible"
		);

		// Without a flip point, or with one above, the limit is the high edge.
		let state = dial(&thrust());
		assert!(near(state.limit(), 2.6e6));
		let above = DialState::new(state.spec().clone().with_flip(Some(Flip {
			value: 2.9e6,
			outcome: Verdict::Holds,
		})));
		assert!(near(above.limit(), 2.6e6));
	}

	#[test]
	fn the_flip_preset_is_named_for_what_it_does_and_only_exists_with_a_flip_point() {
		let plain = dial(&thrust());
		let labels: Vec<_> = plain.presets().into_iter().map(|p| p.label).collect();
		assert_eq!(labels, ["Reported", "Limit"]);

		for (outcome, name) in [
			(Verdict::Breaks, "Breaks here"),
			(Verdict::Holds, "Holds here"),
		] {
			let mut state = DialState::new(plain.spec().clone().with_flip(Some(Flip {
				value: 1.4e6,
				outcome,
			})));
			let presets = state.presets();
			assert_eq!(presets.len(), 3);
			assert_eq!(presets[2].label, name);
			assert!(state.apply(PresetKind::Flip));
			assert!(near(state.value(), 1.4e6));
			assert!(
				state.presets()[2].active,
				"the pill is on at the flip point"
			);
			assert!(!state.presets()[0].active);
		}
		assert!(
			!plain.clone().apply(PresetKind::Flip),
			"there is nothing to apply"
		);
	}

	#[test]
	fn the_value_never_leaves_the_hard_range() {
		let mut state = dial(&thrust());
		state.set(9.0e9);
		assert!(near(state.value(), 3.0e6));
		state.set(-9.0e9);
		assert!(near(state.value(), 1.0e6));
		state.set(f64::NAN);
		assert!(
			near(state.value(), 2.3e6),
			"NaN falls back to the reported value"
		);
		state.set_snapped(f64::INFINITY);
		assert!(near(state.value(), 3.0e6));
	}

	#[test]
	fn the_status_line_says_as_reported_how_far_it_moved_or_beyond() {
		let mut state = dial(&thrust());
		assert_eq!(state.status().text(), "As reported");
		state.set(2.5e6);
		assert_eq!(state.status().text(), "+0.20 MN from reported");
		state.set(1.9e6);
		assert_eq!(state.status().text(), "−0.40 MN from reported");
		assert!(!state.status().is_beyond());
		state.set(1.2e6);
		assert_eq!(state.status().text(), "Beyond the measured range");
		assert!(state.status().is_beyond());
		let mut state = DialState::new(
			state
				.spec()
				.clone()
				.with_edge("strongest gust logged nearby"),
		);
		state.set(2.9e6);
		assert_eq!(
			state.status().text(),
			"Beyond the strongest gust logged nearby"
		);
	}

	#[test]
	fn the_thumb_and_the_reported_tick_sit_along_the_track() {
		let mut state = dial(&thrust());
		assert!(near(state.reported_tick(), 0.65));
		assert!(near(state.thumb(), 0.65));
		state.set(1.0e6);
		assert!(near(state.thumb(), 0.0));
		state.set(3.0e6);
		assert!(near(state.thumb(), 1.0));
		assert!(near(state.reported_tick(), 0.65), "the tick does not move");
	}

	#[test]
	fn a_unit_with_an_offset_snaps_to_round_numbers_in_that_unit() {
		let input = InputSpec::quantity(
			"temperature",
			"Air temperature",
			EngineUnit::Celsius,
			(223.15, 323.15),
			(273.15, 288.15, 303.15),
		);
		let mut state = dial(&input);
		assert_eq!(state.spec().unit.symbol, "°C");
		assert_eq!(state.value_text(), "15 °C");
		state.tap_segment(0);
		// A tap lands on a whole step of degrees Celsius, not on 222.15 K plus a fraction.
		let shown = state.spec().display(state.value());
		assert!((shown / state.spec().step - (shown / state.spec().step).round()).abs() < 1e-6);
		state.set(223.15);
		assert_eq!(state.value_text(), "−50 °C");
	}

	#[test]
	fn a_flip_point_comes_from_the_nearest_crossing_the_engine_found() {
		use plumb_engine::Crossing;
		use plumb_engine::InstrumentId;
		use plumb_engine::Span;

		let crossing = |direction, value, verdict| {
			Crossing {
				direction,
				value,
				verdict_there: verdict,
				value_before: value,
				change_from_start: 0.0,
				change_from_start_fraction: None,
				change_from_reported: 0.0,
				change_from_reported_fraction: None,
				plausible_edge: value,
				beyond_plausible_edge: 0.0,
				beyond_plausible_edge_fraction: None,
				outside_plausible: false,
			}
		};
		let point = |nearest| {
			BreakPoint {
				instrument: InstrumentId::LaunchDeltaV,
				key: "thrust".to_owned(),
				label: "Thrust".to_owned(),
				start_value: 2.3e6,
				reported: 2.3e6,
				plausible: Span::new(1.8e6, 2.3e6, 2.6e6),
				start_verdict: Verdict::Holds,
				goal: plumb_engine::BreakGoal::Breaks,
				already_met: false,
				below: Some(crossing(Direction::Below, 1.4e6, Verdict::Breaks)),
				above: Some(crossing(Direction::Above, 2.9e6, Verdict::Holds)),
				nearest,
				summary: String::new(),
			}
		};
		let below = Flip::from_break_point(&point(Some(Direction::Below))).expect("a crossing");
		assert!(near(below.value, 1.4e6) && below.outcome == Verdict::Breaks);
		let above = Flip::from_break_point(&point(Some(Direction::Above))).expect("a crossing");
		assert!(near(above.value, 2.9e6));
		let nearest_unknown = Flip::from_break_point(&point(None)).expect("falls back to below");
		assert!(near(nearest_unknown.value, 1.4e6));
	}

	#[test]
	fn an_input_without_a_finite_range_is_not_a_dial() {
		let mut input = thrust();
		input.hard.max = f64::INFINITY;
		assert_eq!(DialSpec::from_input(&input), Err(DialError::NotFinite));
		let mut input = thrust();
		input.hard.max = input.hard.min;
		assert_eq!(DialSpec::from_input(&input), Err(DialError::EmptyRange));
	}

	#[test]
	fn numbers_read_the_same_everywhere() {
		assert_eq!(format_number(5000.0, 0), "5,000");
		assert_eq!(format_number(1_234_567.891, 1), "1,234,567.9");
		assert_eq!(format_number(-0.4, 2), "−0.40");
		assert_eq!(format_number(-0.001, 2), "0.00", "no negative zero");
		assert_eq!(format_number(999.0, 0), "999");
	}

	#[test]
	fn the_step_is_one_two_or_five_times_a_power_of_ten() {
		for (target, step) in [
			(0.05, 0.05),
			(0.04, 0.02),
			(87.5, 50.0),
			(2.0, 2.0),
			(1.9, 1.0),
			(0.3, 0.2),
			(7.0, 5.0),
		] {
			assert!(
				near(nice_step(target), step),
				"{target} -> {}",
				nice_step(target)
			);
		}
	}
}
