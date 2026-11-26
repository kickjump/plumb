//! What an instrument returns: a verdict, margins, difficulties, facts, assumptions and geometry.
//!
//! # The verdict rule
//!
//! There is one rule, in [`judge`], and every instrument uses it. Each instrument reduces
//! the claim to one or more [`Margin`]s. A margin compares what the claim *requires* of
//! the world with what the world *makes available*, and its **utilisation** is
//! `required / available`.
//!
//! | Utilisation of the tightest margin | Verdict |
//! |---|---|
//! | above 1 | **Breaks**: the claim asks for more than there is |
//! | above [`STRAINED_FROM`] (0.90) up to 1 | **Strained**: it works, but only near the edge. Less than 10% to spare is smaller than the errors a simple model like this one can hide |
//! | 0.90 or less | **Holds** |
//! | not a finite number, or nothing was claimed to test | **Can't tell** |
//!
//! A margin may also carry a **best case** ([`Margin::with_best_case`]): what the claim would
//! need if every cautious choice the model made were swapped for the most generous reading
//! that is still physically honest. Such a margin only counts as breaking if even its best
//! case is above 1. When the usual reading is above 1 but the best case fits, the model
//! cannot separate "works" from "does not" within its own error, and the margin is
//! **Can't tell**.
//!
//! Across margins, one that definitely breaks decides the verdict (nothing else can rescue
//! it); otherwise a margin that cannot be judged makes the whole finding Can't tell;
//! otherwise the worst margin decides.
//!
//! The verdict is about *consistency under the stated assumptions*. It is never a
//! statement that something did or did not happen.

use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;

use crate::geo::Geometry;
use crate::input::Inputs;
use crate::instrument::InstrumentId;
use crate::unit::DisplayUnit;
use crate::unit::Unit;

/// Utilisation above which a margin counts as [`Verdict::Strained`].
///
/// Chosen so that a result needing more than 90% of what is available is flagged: the
/// remaining 15% is about the size of the error a budget-level model can hide.
pub const STRAINED_FROM: f64 = 0.90;

/// Utilisation values are capped here so they always survive being written as JSON.
pub const UTILISATION_CAP: f64 = 1.0e6;

/// The four possible answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub enum Verdict {
	/// Consistent with plenty of room to spare.
	#[serde(rename = "holds")]
	Holds,
	/// Consistent, but only near the edge of what is plausible.
	#[serde(rename = "strained")]
	Strained,
	/// Inconsistent under these assumptions: it needs more than is available.
	#[serde(rename = "breaks")]
	Breaks,
	/// The check cannot say, for example because nothing was claimed to compare against.
	#[serde(rename = "cant_tell")]
	CantTell,
}

impl Verdict {
	/// The word shown to people.
	pub fn label(self) -> &'static str {
		match self {
			Self::Holds => "Holds",
			Self::Strained => "Strained",
			Self::Breaks => "Breaks",
			Self::CantTell => "Can't tell",
		}
	}

	/// How bad: Holds 0, Strained 1, Breaks 2. `CantTell` has no place on the scale.
	pub fn severity(self) -> Option<u8> {
		match self {
			Self::Holds => Some(0),
			Self::Strained => Some(1),
			Self::Breaks => Some(2),
			Self::CantTell => None,
		}
	}

	/// Whether the claim is consistent (Holds or Strained).
	pub fn is_consistent(self) -> bool {
		matches!(self, Self::Holds | Self::Strained)
	}
}

/// What was required against what was available, with units.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Margin {
	/// A plain description of what is being compared.
	pub label: String,
	/// What the claim asks of the world.
	pub required: f64,
	/// What the world makes available.
	pub available: f64,
	/// SI unit of both numbers.
	pub unit: String,
	/// A friendlier way to show them.
	pub display: Option<DisplayUnit>,
	/// `required / available`, capped at [`UTILISATION_CAP`].
	pub utilisation: f64,
	/// What this margin alone says.
	pub status: Verdict,
	/// How `required` and `available` read as sentences, for display.
	pub required_text: String,
	/// See `required_text`.
	pub available_text: String,
	/// What the claim would need under the most generous reading of the model's own cautious
	/// choices, when the instrument supplies one. A margin with a best case is only
	/// [`Verdict::Breaks`] when the best case is above `available` too.
	#[serde(default)]
	pub best_case_required: Option<f64>,
	/// `best_case_required` written as a sentence piece, for display.
	#[serde(default)]
	pub best_case_text: Option<String>,
}

impl Margin {
	/// Compare `required` against `available`.
	pub fn new(label: &str, required: f64, available: f64, unit: Unit) -> Self {
		let utilisation = utilisation(required, available);
		Self {
			label: label.to_owned(),
			required,
			available,
			unit: unit.symbol().to_owned(),
			display: unit.display(),
			utilisation,
			status: status_of(utilisation),
			required_text: unit.show(required),
			available_text: unit.show(available),
			best_case_required: None,
			best_case_text: None,
		}
	}

	/// An estimated comparison can express fit or uncertainty. Only a separate, supported
	/// limit can rule the claim out. Preserve the estimated quantities and their utilisation.
	#[must_use]
	pub fn as_estimate(mut self) -> Self {
		if self.status == Verdict::Breaks {
			self.status = Verdict::CantTell;
		}
		self
	}

	/// Attach the best case (see the module documentation). If the usual reading breaks but the
	/// best case fits, the margin becomes [`Verdict::CantTell`].
	#[must_use]
	pub fn with_best_case(mut self, best_required: f64, unit: Unit) -> Self {
		self.best_case_required = Some(best_required);
		self.best_case_text = Some(unit.show(best_required));
		if self.status == Verdict::Breaks
			&& status_of(utilisation(best_required, self.available)) != Verdict::Breaks
		{
			self.status = Verdict::CantTell;
		}
		self
	}
}

/// `required / available`, finite and capped. A non-positive `available` with a positive
/// `required` is the cap; a non-positive `required` is zero; anything not finite is NaN.
pub fn utilisation(required: f64, available: f64) -> f64 {
	if !required.is_finite() || !available.is_finite() {
		return f64::NAN;
	}
	if required <= 0.0 {
		return 0.0;
	}
	if available <= 0.0 {
		return UTILISATION_CAP;
	}
	(required / available).min(UTILISATION_CAP)
}

/// The verdict for one utilisation. NaN means "can't tell".
pub fn status_of(u: f64) -> Verdict {
	if u.is_nan() {
		Verdict::CantTell
	} else if u > 1.0 {
		Verdict::Breaks
	} else if u > STRAINED_FROM {
		Verdict::Strained
	} else {
		Verdict::Holds
	}
}

/// The one place where margins become a verdict. A margin that definitely breaks decides it:
/// nothing else can rescue the claim. Otherwise a margin that cannot be judged makes the
/// whole finding "can't tell", and otherwise the worst margin decides. With no margins there
/// is nothing to judge, so the answer is "can't tell".
pub fn judge(margins: &[Margin]) -> Verdict {
	if margins.iter().any(|m| m.status == Verdict::Breaks) {
		return Verdict::Breaks;
	}
	if margins.iter().any(|m| m.status == Verdict::CantTell) {
		return Verdict::CantTell;
	}
	margins
		.iter()
		.map(|m| m.status)
		.max_by_key(|s| s.severity())
		.unwrap_or(Verdict::CantTell)
}

/// Something that makes the claim hard.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Difficulty {
	/// A few words.
	pub title: String,
	/// An explanation a non-specialist can follow.
	pub explanation: String,
	/// Share of the overall difficulty, from 0 to 1. The weights in a finding add up to 1.
	pub weight: f64,
}

/// A number the instrument worked out.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Fact {
	/// A stable machine name.
	pub key: String,
	/// A plain label.
	pub label: String,
	/// The value, SI.
	pub value: f64,
	/// SI unit.
	pub unit: String,
	/// A friendlier way to show it.
	pub display: Option<DisplayUnit>,
	/// The low end of the range this number could take, if it is a range.
	pub low: Option<f64>,
	/// The high end of the range this number could take, if it is a range.
	pub high: Option<f64>,
}

impl Fact {
	/// A single number.
	pub fn new(key: &str, label: &str, value: f64, unit: Unit) -> Self {
		Self {
			key: key.to_owned(),
			label: label.to_owned(),
			value,
			unit: unit.symbol().to_owned(),
			display: unit.display(),
			low: None,
			high: None,
		}
	}

	/// A number with the range it could take.
	#[must_use]
	pub fn between(mut self, low: f64, high: f64) -> Self {
		self.low = Some(low);
		self.high = Some(high);
		self
	}
}

/// Something the instrument assumed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Assumption {
	/// The input it concerns, when it is about one.
	pub key: Option<String>,
	/// The assumption in plain words.
	pub text: String,
}

/// A stretch of time, for example "the sun is in this direction".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TimeWindow {
	/// A plain label.
	pub label: String,
	/// Start, seconds since 1970-01-01 00:00 UTC.
	pub start_s: f64,
	/// End, seconds since 1970-01-01 00:00 UTC.
	pub end_s: f64,
}

/// What an instrument returns.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Finding {
	/// Which instrument produced it.
	pub instrument: InstrumentId,
	/// The claim the verdict is about, in a sentence.
	pub claim: String,
	/// The verdict, from the single rule in [`judge`].
	pub verdict: Verdict,
	/// One plain sentence.
	pub summary: String,
	/// The comparisons the verdict rests on, tightest first.
	pub margins: Vec<Margin>,
	/// What makes this hard, heaviest first.
	pub difficulties: Vec<Difficulty>,
	/// What was computed.
	pub facts: Vec<Fact>,
	/// What was assumed.
	pub assumptions: Vec<Assumption>,
	/// What this model leaves out.
	pub limits: Vec<String>,
	/// Things to draw on the globe.
	pub geometry: Geometry,
	/// Stretches of time, where the instrument has any.
	pub windows: Vec<TimeWindow>,
	/// Every input value used, including defaults.
	pub inputs: Inputs,
	/// Keys that took a default because they were not supplied.
	pub defaulted: Vec<String>,
}

impl Finding {
	/// The fact with `key`, if present.
	pub fn fact(&self, key: &str) -> Option<&Fact> {
		self.facts.iter().find(|f| f.key == key)
	}

	/// Inputs for `target` taken from this finding's facts wherever a fact's key matches an input
	/// key of `target`. This is how one instrument feeds the next: `launch.ascent` computes
	/// `staging_altitude`, `staging_speed` and so on, which are inputs of `booster.return`.
	pub fn carry_over(&self, target: InstrumentId) -> Inputs {
		let spec = crate::instrument::describe(target);
		Inputs(
			self.facts
				.iter()
				.filter(|f| spec.inputs.iter().any(|i| i.key == f.key))
				.map(|f| (f.key.clone(), f.value))
				.collect(),
		)
	}
}

/// Collects the pieces of a finding and applies the verdict rule once at the end.
pub(crate) struct FindingBuilder {
	pub id: InstrumentId,
	pub claim: String,
	pub margins: Vec<Margin>,
	pub difficulties: Vec<Difficulty>,
	pub facts: Vec<Fact>,
	pub assumptions: Vec<Assumption>,
	pub geometry: Geometry,
	pub windows: Vec<TimeWindow>,
}

impl FindingBuilder {
	pub fn new(id: InstrumentId, claim: &str) -> Self {
		Self {
			id,
			claim: claim.to_owned(),
			margins: Vec::new(),
			difficulties: Vec::new(),
			facts: Vec::new(),
			assumptions: Vec::new(),
			geometry: Geometry::default(),
			windows: Vec::new(),
		}
	}

	pub fn margin(&mut self, m: Margin) {
		self.margins.push(m);
	}

	pub fn fact(&mut self, f: Fact) {
		self.facts.push(f);
	}

	pub fn assume(&mut self, key: Option<&str>, text: &str) {
		self.assumptions.push(Assumption {
			key: key.map(str::to_owned),
			text: text.to_owned(),
		});
	}

	/// Add a difficulty with a raw (unnormalised, non-negative) weight.
	pub fn difficulty(&mut self, title: &str, explanation: &str, raw_weight: f64) {
		self.difficulties.push(Difficulty {
			title: title.to_owned(),
			explanation: explanation.to_owned(),
			weight: if raw_weight.is_finite() {
				raw_weight.max(0.0)
			} else {
				0.0
			},
		});
	}

	/// Finish: sort, normalise weights, drop any non-finite facts, and judge.
	pub fn finish(
		mut self,
		summary: impl FnOnce(Verdict, &[Margin]) -> String,
		limits: &[String],
		resolved: &crate::input::Resolved,
	) -> Finding {
		self.margins.sort_by(|a, b| {
			b.utilisation
				.partial_cmp(&a.utilisation)
				.unwrap_or(core::cmp::Ordering::Equal)
		});
		self.facts.retain(|f| f.value.is_finite());
		// A margin that could not be computed keeps its "can't tell" status but carries plain zeros,
		// so every finding survives a round trip through JSON (which has no NaN).
		for m in &mut self.margins {
			if !(m.required.is_finite() && m.available.is_finite() && m.utilisation.is_finite()) {
				m.required = 0.0;
				m.available = 0.0;
				m.utilisation = 0.0;
				m.status = Verdict::CantTell;
			}
			if m.best_case_required.is_some_and(|b| !b.is_finite()) {
				m.best_case_required = None;
				m.best_case_text = None;
			}
		}
		for f in &mut self.facts {
			f.low = f.low.filter(|v| v.is_finite());
			f.high = f.high.filter(|v| v.is_finite());
		}
		for p in &mut self.geometry.paths {
			p.points.retain(|g| {
				g.lat_deg.is_finite()
					&& g.lon_deg.is_finite()
					&& g.alt_m.is_finite()
					&& g.t_s.is_finite()
			});
		}
		self.geometry.points.retain(|m| {
			m.at.lat_deg.is_finite() && m.at.lon_deg.is_finite() && m.at.alt_m.is_finite()
		});
		self.geometry.rings.retain(|r| {
			r.radius_m.is_finite()
				&& r.points
					.iter()
					.all(|g| g.lat_deg.is_finite() && g.lon_deg.is_finite())
		});
		// Every whole-number input that was given as a fraction and rounded is declared here, once,
		// so that no instrument can forget to say what it rounded.
		self.assumptions.extend(resolved.rounding_assumptions());
		let verdict = judge(&self.margins);
		let total: f64 = self.difficulties.iter().map(|d| d.weight).sum();
		if total > 0.0 {
			for d in &mut self.difficulties {
				d.weight /= total;
			}
		}
		self.difficulties.sort_by(|a, b| {
			b.weight
				.partial_cmp(&a.weight)
				.unwrap_or(core::cmp::Ordering::Equal)
		});
		let summary = summary(verdict, &self.margins);
		Finding {
			instrument: self.id,
			claim: self.claim,
			verdict,
			summary,
			margins: self.margins,
			difficulties: self.difficulties,
			facts: self.facts,
			assumptions: self.assumptions,
			limits: limits.to_vec(),
			geometry: self.geometry,
			windows: self.windows,
			inputs: Inputs(resolved.values().clone()),
			defaulted: resolved.defaulted.clone(),
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn rule_thresholds() {
		assert_eq!(status_of(0.5), Verdict::Holds);
		assert_eq!(status_of(0.90), Verdict::Holds);
		assert_eq!(status_of(0.91), Verdict::Strained);
		assert_eq!(status_of(1.0), Verdict::Strained);
		assert_eq!(status_of(1.0001), Verdict::Breaks);
		assert_eq!(status_of(f64::NAN), Verdict::CantTell);
	}

	#[test]
	fn worst_margin_decides() {
		let a = Margin::new("a", 1.0, 10.0, Unit::Metre);
		let b = Margin::new("b", 9.5, 10.0, Unit::Metre);
		let c = Margin::new("c", 11.0, 10.0, Unit::Metre);
		assert_eq!(judge(&[a.clone(), b.clone()]), Verdict::Strained);
		assert_eq!(judge(&[a, b, c]), Verdict::Breaks);
		assert_eq!(judge(&[]), Verdict::CantTell);
	}

	#[test]
	fn a_definite_break_is_not_rescued_by_a_margin_that_cannot_be_judged() {
		let broken = Margin::new("a", 11.0, 10.0, Unit::Metre);
		let unknown = Margin::new("b", f64::NAN, 10.0, Unit::Metre);
		assert_eq!(judge(&[unknown.clone(), broken]), Verdict::Breaks);
		assert_eq!(judge(&[unknown]), Verdict::CantTell);
	}

	#[test]
	fn a_best_case_that_fits_turns_a_break_into_cant_tell() {
		let m = Margin::new("a", 11.0, 10.0, Unit::Metre);
		assert_eq!(m.status, Verdict::Breaks);
		assert_eq!(
			m.clone().with_best_case(9.5, Unit::Metre).status,
			Verdict::CantTell
		);
		assert_eq!(
			m.clone().with_best_case(10.5, Unit::Metre).status,
			Verdict::Breaks
		);
		// A margin that fits is never changed by a best case.
		let fine = Margin::new("a", 9.5, 10.0, Unit::Metre).with_best_case(5.0, Unit::Metre);
		assert_eq!(fine.status, Verdict::Strained);
	}

	#[test]
	fn utilisation_edge_cases() {
		assert_eq!(utilisation(0.0, 5.0), 0.0);
		assert_eq!(utilisation(1.0, 0.0), UTILISATION_CAP);
		assert!(utilisation(f64::NAN, 1.0).is_nan());
		assert!(utilisation(1e30, 1e-30) <= UTILISATION_CAP);
	}
}
