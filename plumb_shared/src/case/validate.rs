//! Semantic validation for the case format.

use std::collections::BTreeSet;

use plumb_engine::EngineError;
use plumb_engine::InstrumentId;
use plumb_engine::describe;

use super::CaseDocument;
use super::CaseSource;
use super::Claim;
use super::ClaimCheck;
use super::EventTime;
use super::Fit;
use super::PhysicsCheck;
use super::Place;
use super::Point;
use super::Prompt;
use super::json::check_version;
use crate::validation::InvalidField;
use crate::validation::Result;
use crate::validation::number;
use crate::validation::optional_text;
use crate::validation::slug;
use crate::validation::text;
use crate::validation::web_url;

impl Point {
	/// Checks the coordinates in decimal degrees.
	///
	/// # Errors
	///
	/// Returns the name of the invalid coordinate within the supplied field path.
	pub fn validate(self, field: &str) -> Result {
		number(&format!("{field}.lat_deg"), self.lat_deg, -90.0, 90.0)?;
		number(&format!("{field}.lon_deg"), self.lon_deg, -180.0, 180.0)
	}
}

impl Place {
	/// Checks the coordinates and the display label.
	///
	/// # Errors
	///
	/// Returns the name of the invalid field.
	pub fn validate(&self, field: &str) -> Result {
		text(&format!("{field}.label"), &self.label, 120)?;
		self.point.validate(&format!("{field}.point"))
	}
}

impl CaseDocument {
	/// Checks document metadata, cross-references, and the engine's input rules.
	///
	/// # Errors
	///
	/// Returns the path of the first invalid field and the reason it failed.
	pub fn validate(&self) -> Result {
		self.validate_content()?;
		self.encoded()?;
		Ok(())
	}

	pub(super) fn validate_content(&self) -> Result {
		check_version(self.version)?;
		self.validate_version_shape()?;

		slug("slug", &self.slug)?;
		text("title", &self.title, 160)?;
		text("summary", &self.summary, 320)?;

		if self.summary.contains(['\r', '\n']) {
			return Err(InvalidField::new("summary", "expected a single line"));
		}

		match &self.prompt {
			Prompt::Question { text: question } => text("prompt.text", question, 1000)?,
			Prompt::Link { url } => web_url("prompt.url", url)?,
		}

		self.place.validate("place")?;
		validate_time("time", self.time)?;
		count("sources", self.sources.len(), 1, 64)?;
		count("claims", self.claims.len(), 1, 32)?;
		count("hypotheses", self.hypotheses.len(), 0, 12)?;
		count("evidence", self.evidence.len(), 0, 64)?;
		count("unknowns", self.unknowns.len(), 0, 32)?;

		let sources = unique_ids(
			"sources",
			self.sources.iter().map(|source| source.id.as_str()),
		)?;
		let claims = unique_ids("claims", self.claims.iter().map(|claim| claim.id.as_str()))?;
		let hypotheses = unique_ids(
			"hypotheses",
			self.hypotheses.iter().map(|item| item.id.as_str()),
		)?;

		for (index, source) in self.sources.iter().enumerate() {
			source.validate(&format!("sources[{index}]"))?;
		}

		for (index, claim) in self.claims.iter().enumerate() {
			claim.validate(&format!("claims[{index}]"), &sources)?;
		}

		self.validate_explanations(&sources, &hypotheses)?;

		for (index, unknown) in self.unknowns.iter().enumerate() {
			let path = format!("unknowns[{index}]");
			text(&format!("{path}.question"), &unknown.question, 500)?;
			text(&format!("{path}.would_settle"), &unknown.would_settle, 2000)?;
			count(&format!("{path}.held_by"), unknown.held_by.len(), 0, 16)?;

			for (person, holder) in unknown.held_by.iter().enumerate() {
				text(&format!("{path}.held_by[{person}]"), holder, 160)?;
			}

			references(
				&format!("{path}.claim_ids"),
				&unknown.claim_ids,
				&claims,
				false,
			)?;
		}

		self.validate_sections(&sources, &claims, &hypotheses)?;
		Ok(())
	}

	fn validate_explanations(
		&self,
		sources: &BTreeSet<&str>,
		hypotheses: &BTreeSet<&str>,
	) -> Result {
		for (index, hypothesis) in self.hypotheses.iter().enumerate() {
			let path = format!("hypotheses[{index}]");
			text(&format!("{path}.title"), &hypothesis.title, 160)?;
			text(
				&format!("{path}.description"),
				&hypothesis.description,
				2000,
			)?;
		}

		let mut evidence_ids = BTreeSet::new();
		for (index, row) in self.evidence.rows().enumerate() {
			let evidence = &row.observation;
			let path = format!("evidence[{index}]");
			if let Some(id) = &row.id {
				slug(&format!("{path}.id"), id)?;
				if !evidence_ids.insert(id) {
					return Err(InvalidField::new(
						format!("{path}.id"),
						"duplicate evidence ID",
					));
				}
			} else if self.walkthrough.is_some()
				&& evidence.fits.values().any(|fit| *fit == Fit::DoesNotFit)
			{
				return Err(InvalidField::new(
					format!("{path}.id"),
					"walkthrough balance needs a stable evidence ID",
				));
			}
			text(&format!("{path}.text"), &evidence.text, 2000)?;
			references(
				&format!("{path}.source_ids"),
				&evidence.source_ids,
				sources,
				true,
			)?;

			if evidence.fits.len() != hypotheses.len()
				|| !evidence
					.fits
					.keys()
					.all(|key| hypotheses.contains(key.as_str()))
			{
				return Err(InvalidField::new(
					format!("{path}.fits"),
					"expected exactly one judgement for each hypothesis",
				));
			}
		}

		Ok(())
	}
}

impl CaseSource {
	fn validate(&self, path: &str) -> Result {
		if let Some(url) = &self.url {
			web_url(&format!("{path}.url"), url)?;
		}

		text(&format!("{path}.title"), &self.title, 300)?;
		optional_text(&format!("{path}.site"), self.site.as_deref(), 160)?;
		optional_text(&format!("{path}.author"), self.author.as_deref(), 160)?;
		optional_text(&format!("{path}.excerpt"), self.excerpt.as_deref(), 4000)?;

		if self
			.published_at
			.is_some_and(|published| published > self.retrieved_at)
		{
			return Err(InvalidField::new(
				format!("{path}.retrieved_at"),
				"precedes publication",
			));
		}

		if self.content_sha256.as_ref().is_some_and(|hash| {
			hash.len() != 64 || !hash.bytes().all(|byte| byte.is_ascii_hexdigit())
		}) {
			return Err(InvalidField::new(
				format!("{path}.content_sha256"),
				"expected 64 hexadecimal digits",
			));
		}

		Ok(())
	}
}

impl Claim {
	fn validate(&self, path: &str, sources: &BTreeSet<&str>) -> Result {
		text(&format!("{path}.statement"), &self.statement, 500)?;
		references(
			&format!("{path}.source_ids"),
			&self.source_ids,
			sources,
			true,
		)?;
		self.place.validate(&format!("{path}.place"))?;
		validate_time(&format!("{path}.time"), self.time)?;

		match &self.check {
			ClaimCheck::Physics(check) => check.validate(&format!("{path}.check.physics"), sources),
			ClaimCheck::Evidence(check) => {
				text(
					&format!("{path}.check.evidence.question"),
					&check.question,
					500,
				)?;
				text(
					&format!("{path}.check.evidence.would_settle"),
					&check.would_settle,
					2000,
				)
			}
		}
	}
}

impl PhysicsCheck {
	fn validate(&self, path: &str, sources: &BTreeSet<&str>) -> Result {
		let instrument = describe(self.instrument);
		let keys = instrument
			.inputs
			.iter()
			.map(|input| input.key.as_str())
			.collect();

		references(&format!("{path}.dials"), &self.dials, &keys, false)?;

		for (key, value) in &self.inputs.0 {
			let field = format!("{path}.inputs.{key}");
			let spec = instrument
				.inputs
				.iter()
				.find(|spec| &spec.key == key)
				.ok_or_else(|| InvalidField::new(&field, "unknown instrument input"))?;
			number(&field, *value, spec.hard.min, spec.hard.max)?;
		}

		for key in self.assumptions.keys() {
			if !keys.contains(key.as_str()) {
				return Err(InvalidField::new(
					format!("{path}.assumptions.{key}"),
					"unknown instrument input",
				));
			}
		}

		for spec in &instrument.inputs {
			let key = &spec.key;
			let assumption_path = format!("{path}.assumptions.{key}");
			let assumption = self.assumptions.get(key);

			if self.inputs.get(key).is_none() {
				// Older cases had no way to specify these bounds. Their engine defaults
				// mean unknown, so omission adds no evidence to the case.
				if assumption.is_none()
					&& !self.dials.contains(key)
					&& matches!(
						(self.instrument, key.as_str()),
						(InstrumentId::SightHorizon, "refraction_upper_bound")
							| (InstrumentId::MotionTravel, "verified_speed_limit")
					) {
					continue;
				}
				return Err(InvalidField::new(
					format!("{path}.inputs.{key}"),
					"missing baseline value",
				));
			}

			let assumption = assumption
				.ok_or_else(|| InvalidField::new(&assumption_path, "missing input assumption"))?;

			if let Some(reported) = assumption.reported {
				number(
					&format!("{assumption_path}.reported"),
					reported,
					spec.hard.min,
					spec.hard.max,
				)?;
			}

			let plausible = assumption.plausible;
			let range = format!("{assumption_path}.plausible");

			number(
				&format!("{range}.low"),
				plausible.low,
				spec.hard.min,
				spec.hard.max,
			)?;
			number(
				&format!("{range}.likely"),
				plausible.likely,
				plausible.low,
				spec.hard.max,
			)?;
			number(
				&format!("{range}.high"),
				plausible.high,
				plausible.likely,
				spec.hard.max,
			)?;
			references(
				&format!("{assumption_path}.source_ids"),
				&assumption.source_ids,
				sources,
				true,
			)?;
		}

		plumb_engine::instrument::evaluate_with(&instrument, &self.inputs)
			.map_err(|error| engine_error(&format!("{path}.inputs"), &error))?;

		Ok(())
	}
}

fn engine_error(path: &str, error: &EngineError) -> InvalidField {
	let path = match error {
		EngineError::UnknownInput { key, .. }
		| EngineError::NotFinite { key }
		| EngineError::OutOfRange { key, .. } => format!("{path}.{key}"),
		_ => path.to_owned(),
	};

	InvalidField::new(path, error.to_string())
}

fn validate_time(path: &str, time: Option<EventTime>) -> Result {
	if let Some(time) = time
		&& time.end.is_some_and(|end| end < time.start)
	{
		return Err(InvalidField::new(
			format!("{path}.end"),
			"precedes the start",
		));
	}

	Ok(())
}

pub(super) fn count(field: &str, length: usize, min: usize, max: usize) -> Result {
	if !(min..=max).contains(&length) {
		return Err(InvalidField::new(
			field,
			format!("expected between {min} and {max} entries"),
		));
	}

	Ok(())
}

pub(super) fn unique_ids<'a>(
	field: &str,
	ids: impl Iterator<Item = &'a str>,
) -> Result<BTreeSet<&'a str>> {
	let mut seen = BTreeSet::new();

	for (index, id) in ids.enumerate() {
		let path = format!("{field}[{index}].id");
		slug(&path, id)?;

		if !seen.insert(id) {
			return Err(InvalidField::new(path, "duplicate ID"));
		}
	}

	Ok(seen)
}

pub(super) fn references(
	field: &str,
	refs: &[String],
	known: &BTreeSet<&str>,
	required: bool,
) -> Result {
	count(field, refs.len(), usize::from(required), known.len())?;
	let mut seen = BTreeSet::new();

	for (index, id) in refs.iter().enumerate() {
		if !known.contains(id.as_str()) || !seen.insert(id.as_str()) {
			return Err(InvalidField::new(
				format!("{field}[{index}]"),
				"unknown or duplicate reference",
			));
		}
	}

	Ok(())
}
