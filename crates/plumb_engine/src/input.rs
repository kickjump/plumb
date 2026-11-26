//! Inputs: what each instrument needs, with ranges and sources, and the values handed to it.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;

use crate::error::EngineError;
use crate::error::Result;
use crate::finding::Assumption;
use crate::unit::DisplayUnit;
use crate::unit::Unit;
use crate::unit::sig4;

/// Where a number comes from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Source {
	/// What the source is, in a few words.
	pub label: String,
	/// A link to it, when there is one.
	pub url: Option<String>,
}

impl Source {
	/// A source with a link.
	pub fn new(label: &str, url: &str) -> Self {
		Self {
			label: label.to_owned(),
			url: Some(url.to_owned()),
		}
	}

	/// A source without a link (for example "this engine's own modelling choice").
	pub fn note(label: &str) -> Self {
		Self {
			label: label.to_owned(),
			url: None,
		}
	}
}

/// A plausible range: the lowest, the most likely and the highest value that reality could
/// reasonably take, in SI units.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Span {
	/// The lowest plausible value.
	pub low: f64,
	/// The most likely value.
	pub likely: f64,
	/// The highest plausible value.
	pub high: f64,
}

impl Span {
	/// A span from low, likely, high.
	pub const fn new(low: f64, likely: f64, high: f64) -> Self {
		Self { low, likely, high }
	}

	/// A span with no spread: the value is known (or is a choice, not a measurement).
	pub const fn exact(v: f64) -> Self {
		Self {
			low: v,
			likely: v,
			high: v,
		}
	}

	/// Whether low ≤ likely ≤ high and all three are finite.
	pub fn is_ordered(&self) -> bool {
		self.low.is_finite()
			&& self.likely.is_finite()
			&& self.high.is_finite()
			&& self.low <= self.likely
			&& self.likely <= self.high
	}

	/// Whether the span has any spread.
	pub fn is_spread(&self) -> bool {
		self.high > self.low
	}
}

/// The most extreme values physics or geometry allows for an input.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Range {
	/// Smallest allowed value.
	pub min: f64,
	/// Largest allowed value.
	pub max: f64,
}

/// How many plausible-range widths a dial shows beyond each end of the plausible range.
pub const DISPLAY_PAD_WIDTHS: f64 = 1.0;

/// How far either side of a single value a dial shows, in multiples of that value, when the
/// plausible range has no spread (a choice, not a measurement).
pub const DISPLAY_PAD_OF_VALUE: f64 = 2.0;

/// The share of the hard range a dial shows either side of zero for a choice whose value is zero.
pub const DISPLAY_PAD_OF_HARD: f64 = 0.05;

/// The range a dial should draw for an input, derived from its two other ranges.
///
/// * With a spread, the dial shows the plausible range plus [`DISPLAY_PAD_WIDTHS`] plausible-range
///   widths on each side: the plausible values fill the middle third, and the person can push one
///   full width past either end.
/// * With no spread (a setting such as a place or a distance that is the claim), it shows the value
///   plus or minus [`DISPLAY_PAD_OF_VALUE`] times its size, or, for a value of zero, plus
///   [`DISPLAY_PAD_OF_HARD`] of the hard range's width.
///
/// The result is clamped to `hard`, so it is never wider, and always contains the plausible range
/// (when that lies inside `hard`).
pub fn derive_display_range(hard: Range, plausible: Span) -> Range {
	let (lo, hi) = if plausible.is_spread() {
		let pad = (plausible.high - plausible.low) * DISPLAY_PAD_WIDTHS;
		(plausible.low - pad, plausible.high + pad)
	} else {
		let v = plausible.likely;
		let pad = if v == 0.0 {
			(hard.max - hard.min) * DISPLAY_PAD_OF_HARD
		} else {
			v.abs() * DISPLAY_PAD_OF_VALUE
		};
		(v - pad, v + pad)
	};
	Range {
		min: lo.max(hard.min).min(plausible.low.max(hard.min)),
		max: hi.min(hard.max).max(plausible.high.min(hard.max)),
	}
}

/// Whether an input is a measured quantity or a choice made by the person.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum InputRole {
	/// A physical quantity that is only known to within a range. Robustness samples these.
	Quantity,
	/// A choice or a switch (a place, a mode, a time). Robustness holds these fixed unless asked.
	Setting,
}

/// One input to an instrument.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct InputSpec {
	/// The machine name, used in [`Inputs`].
	pub key: String,
	/// A plain label.
	pub label: String,
	/// A sentence explaining the term for a non-specialist.
	pub help: String,
	/// The SI unit the value is stored in.
	pub unit: String,
	/// A friendlier way to show the value, when the SI form is awkward (radians, kilograms).
	pub display: Option<DisplayUnit>,
	/// Whether this is a measured quantity or a setting.
	pub role: InputRole,
	/// The hard physical range: values outside it are refused.
	pub hard: Range,
	/// The plausible range with its most likely value.
	pub plausible: Span,
	/// The stretch of values a dial for this input should draw: wide enough to show the plausible
	/// range with room to push past it on both sides, and never wider than the hard range. See
	/// [`derive_display_range`] for the rule.
	pub display_range: Range,
	/// What the claim under test says this value is, when it says so.
	pub reported: Option<f64>,
	/// Where the plausible range comes from.
	pub sources: Vec<Source>,
	/// Whether this input only makes sense as a whole number: a count, or a switch stored as 0 or 1.
	/// A fraction is rounded to the nearest whole number, and the finding says so.
	#[serde(default, skip_serializing_if = "is_false")]
	pub whole: bool,
}

// `skip_serializing_if` hands the field over by reference, whatever its size.
#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_false(b: &bool) -> bool {
	!*b
}

impl InputSpec {
	/// A measured quantity. `hard` is `(min, max)`, `plausible` is `(low, likely, high)`.
	pub fn quantity(
		key: &str,
		label: &str,
		unit: Unit,
		hard: (f64, f64),
		plausible: (f64, f64, f64),
	) -> Self {
		let hard = Range {
			min: hard.0,
			max: hard.1,
		};
		let plausible = Span::new(plausible.0, plausible.1, plausible.2);
		Self {
			key: key.to_owned(),
			label: label.to_owned(),
			help: String::new(),
			unit: unit.symbol().to_owned(),
			display: unit.display(),
			role: InputRole::Quantity,
			hard,
			plausible,
			display_range: derive_display_range(hard, plausible),
			reported: None,
			sources: Vec::new(),
			whole: matches!(unit, Unit::Count | Unit::Flag),
		}
	}

	/// A setting: a choice, not a measurement. Its plausible range has no spread.
	pub fn setting(key: &str, label: &str, unit: Unit, hard: (f64, f64), value: f64) -> Self {
		let mut s = Self::quantity(key, label, unit, hard, (value, value, value));
		s.role = InputRole::Setting;
		s.sources.push(Source::note(
			"A choice made by the person asking, not a measured quantity",
		));
		s
	}

	/// Add the plain-language explanation.
	#[must_use]
	pub fn help(mut self, help: &str) -> Self {
		help.clone_into(&mut self.help);
		self
	}

	/// Add a source.
	#[must_use]
	pub fn source(mut self, source: Source) -> Self {
		self.sources.push(source);
		self
	}

	/// Work the display range out again after the plausible range has been replaced (for example by
	/// a vehicle preset).
	pub fn refresh_display_range(&mut self) {
		self.display_range = derive_display_range(self.hard, self.plausible);
	}

	/// The value used when nobody supplies one: the reported value, else the most likely.
	pub fn default_value(&self) -> f64 {
		self.reported.unwrap_or(self.plausible.likely)
	}

	/// The unit as a person reads it, for building sentences.
	pub fn show(&self, si: f64) -> String {
		let (v, sym) = self.display.as_ref().map_or((si, self.unit.as_str()), |d| {
			(si * d.scale + d.offset, d.symbol.as_str())
		});
		let sym = if sym == "1" {
			String::new()
		} else {
			format!(" {sym}")
		};
		format!("{}{sym}", crate::unit::sig4(v))
	}
}

/// The values for one run: input key to SI value. Keys left out take the instrument's
/// reported value if it has one, otherwise the most likely value.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct Inputs(pub BTreeMap<String, f64>);

impl Inputs {
	/// No values: everything takes its default.
	pub fn new() -> Self {
		Self::default()
	}

	/// Set one value (SI units) and return `self`.
	#[must_use]
	pub fn with(mut self, key: &str, value: f64) -> Self {
		self.0.insert(key.to_owned(), value);
		self
	}

	/// Set one value in place.
	pub fn set(&mut self, key: &str, value: f64) {
		self.0.insert(key.to_owned(), value);
	}

	/// Read one value.
	pub fn get(&self, key: &str) -> Option<f64> {
		self.0.get(key).copied()
	}

	/// Add all of `other`'s values, replacing any that clash.
	#[must_use]
	pub fn merged(mut self, other: &Self) -> Self {
		for (k, v) in &other.0 {
			self.0.insert(k.clone(), *v);
		}
		self
	}
}

/// Inputs that have been checked against an instrument's spec, with defaults filled in.
#[derive(Debug, Clone, PartialEq)]
pub struct Resolved {
	values: BTreeMap<String, f64>,
	/// The keys that were not supplied and took a default.
	pub defaulted: Vec<String>,
	/// Whole-number inputs that were given as fractions: the key and the value that was given.
	rounded: Vec<(String, f64)>,
}

impl Resolved {
	/// Check `inputs` against `specs` and fill the gaps. An input that only makes sense as a
	/// whole number is rounded to the nearest one, so the values here are the ones used.
	pub(crate) fn new(instrument: &str, specs: &[InputSpec], inputs: &Inputs) -> Result<Self> {
		for key in inputs.0.keys() {
			if !specs.iter().any(|s| &s.key == key) {
				return Err(EngineError::UnknownInput {
					instrument: instrument.to_owned(),
					key: key.clone(),
				});
			}
		}
		let mut values = BTreeMap::new();
		let mut defaulted = Vec::new();
		let mut rounded = Vec::new();
		for spec in specs {
			let value = if let Some(v) = inputs.get(&spec.key) {
				v
			} else {
				defaulted.push(spec.key.clone());
				spec.default_value()
			};
			if !value.is_finite() {
				return Err(EngineError::NotFinite {
					key: spec.key.clone(),
				});
			}
			if value < spec.hard.min || value > spec.hard.max {
				return Err(EngineError::OutOfRange {
					key: spec.key.clone(),
					value,
					min: spec.hard.min,
					max: spec.hard.max,
				});
			}
			// The range above is checked against the value given, so rounding never brings a value
			// that was outside it back in: 7.4 engines on a range ending at 7 is refused, not read as 7.
			let used = if spec.whole { value.round() } else { value };
			if used != value {
				rounded.push((spec.key.clone(), value));
			}
			values.insert(spec.key.clone(), used);
		}
		Ok(Self {
			values,
			defaulted,
			rounded,
		})
	}

	/// The value for `key`. A key that is not in the spec is a bug in an instrument, and
	/// returns NaN so that the finding becomes "can't tell" rather than a wrong number.
	pub fn v(&self, key: &str) -> f64 {
		self.values.get(key).copied().unwrap_or(f64::NAN)
	}

	pub(crate) fn was_rounded(&self, key: &str) -> bool {
		self.rounded.iter().any(|(rounded, _)| rounded == key)
	}

	/// All resolved values.
	pub fn values(&self) -> &BTreeMap<String, f64> {
		&self.values
	}

	/// One assumption for each whole-number input that was given as a fraction: what was given,
	/// and the whole number used in its place. Add them to the finding so the rounding is open.
	#[must_use]
	pub fn rounding_assumptions(&self) -> Vec<Assumption> {
		self.rounded
			.iter()
			.map(|(key, given)| {
				Assumption {
					key: Some(key.clone()),
					text: format!(
						"{} was given for this, but it has to be a whole number, so {} was used.",
						sig4(*given),
						sig4(self.v(key))
					),
				}
			})
			.collect()
	}
}
