//! Semantic validation for version 2 case investigation sections.

use std::collections::BTreeSet;

use super::ActorEntity;
use super::Author;
use super::BenefitsLedger;
use super::CaseDocument;
use super::Explainer;
use super::GlobePosition;
use super::HypothesisLedger;
use super::NarratedSentence;
use super::OfficialAccountRef;
use super::PrecedentOutcome;
use super::PrecedentSet;
use super::Walkthrough;
use super::WalkthroughCamera;
use super::validate::count;
use super::validate::references;
use super::validate::unique_ids;
use crate::validation::InvalidField;
use crate::validation::Result;
use crate::validation::number;
use crate::validation::optional_text;
use crate::validation::text;

pub(super) const MAX_EXPLAINER_BYTES: usize = 32 * 1024;
const MAX_EXPLAINERS_TOTAL_BYTES: usize = 64 * 1024;
const MAX_GLOBE_ALTITUDE_M: f64 = 100_000_000.0;

impl CaseDocument {
	pub(super) fn validate_sections(
		&self,
		sources: &BTreeSet<&str>,
		claims: &BTreeSet<&str>,
		hypotheses: &BTreeSet<&str>,
	) -> Result {
		count("authors", self.authors.len(), 0, 16)?;
		for (index, author) in self.authors.iter().enumerate() {
			let (name, model) = match author {
				Author::Person { name } => (name, None),
				Author::Agent { name, model } => (name, Some(model.as_str())),
			};
			plain_text(&format!("authors[{index}].name"), name, 160)?;
			optional_text(&format!("authors[{index}].model"), model, 160)?;
		}
		if let Some(ledger) = &self.ledger {
			self.validate_ledger(ledger, hypotheses)?;
		}
		if let Some(precedents) = &self.precedents {
			validate_precedents(precedents, sources)?;
		}
		if let Some(walkthrough) = &self.walkthrough {
			validate_walkthrough(walkthrough, sources, claims, hypotheses)?;
			self.walkthrough_playback()?;
		}
		validate_explainers(&self.explainers, sources, claims)
	}

	fn cited_excerpt(&self, field: &str, id: &str) -> Result {
		if self
			.source(id)
			.is_none_or(|source| source.excerpt.is_none())
		{
			return Err(InvalidField::new(
				field,
				"expected a case source with an excerpt",
			));
		}
		Ok(())
	}

	fn validate_ledger(&self, ledger: &BenefitsLedger, hypotheses: &BTreeSet<&str>) -> Result {
		if hypotheses.is_empty()
			|| ledger.by_hypothesis.len() != hypotheses.len()
			|| !ledger
				.by_hypothesis
				.keys()
				.all(|id| hypotheses.contains(id.as_str()))
		{
			return Err(InvalidField::new(
				"ledger.by_hypothesis",
				"expected a documented or missing entry for every hypothesis",
			));
		}

		match &ledger.official_account {
			OfficialAccountRef::Included {
				hypothesis_id,
				source_id,
			} => {
				if !hypotheses.contains(hypothesis_id.as_str()) {
					return Err(InvalidField::new(
						"ledger.official_account.hypothesis_id",
						"unknown hypothesis reference",
					));
				}
				self.cited_excerpt("ledger.official_account.source_id", source_id)?;
			}
			OfficialAccountRef::Missing { reason } => {
				plain_text("ledger.official_account.reason", reason, 500)?;
			}
		}

		count("ledger.actors", ledger.actors.len(), 0, 64)?;
		unique_ids(
			"ledger.actors",
			ledger.actors.iter().map(|actor| actor.id.as_str()),
		)?;
		for (index, actor) in ledger.actors.iter().enumerate() {
			let path = format!("ledger.actors[{index}]");
			plain_text(&format!("{path}.name"), &actor.name, 160)?;
			if [
				"they",
				"them",
				"people",
				"the people",
				"those people",
				"elites",
			]
			.iter()
			.any(|label| actor.name.trim().eq_ignore_ascii_case(label))
			{
				return Err(InvalidField::new(
					format!("{path}.name"),
					"expected a specific actor",
				));
			}
			match &actor.entity {
				ActorEntity::State | ActorEntity::Organisation => {}
				ActorEntity::Office {
					institution,
					holder,
				} => {
					plain_text(&format!("{path}.entity.institution"), institution, 160)?;
					optional_text(&format!("{path}.entity.holder"), holder.as_deref(), 160)?;
				}
				ActorEntity::PublicPerson {
					public_role,
					affiliation,
				} => {
					plain_text(&format!("{path}.entity.public_role"), public_role, 160)?;
					optional_text(
						&format!("{path}.entity.affiliation"),
						affiliation.as_deref(),
						160,
					)?;
				}
			}
			self.cited_excerpt(&format!("{path}.source_id"), &actor.source_id)?;
		}

		for (id, section) in &ledger.by_hypothesis {
			let path = format!("ledger.by_hypothesis.{id}");
			match section {
				HypothesisLedger::Missing { reason } => {
					plain_text(&format!("{path}.reason"), reason, 500)?;
				}
				HypothesisLedger::Documented { entries } => {
					count(&format!("{path}.entries"), entries.len(), 1, 32)?;
					for (index, entry) in entries.iter().enumerate() {
						let path = format!("{path}.entries[{index}]");
						let actor = ledger
							.actors
							.iter()
							.find(|actor| actor.id == entry.actor_id)
							.ok_or_else(|| {
								InvalidField::new(format!("{path}.actor_id"), "unknown actor")
							})?;
						if actor.source_id == entry.source_id {
							return Err(InvalidField::new(
								format!("{path}.source_id"),
								"cite the entry separately from the actor's identity",
							));
						}
						plain_text(&format!("{path}.summary"), &entry.summary, 600)?;
						self.cited_excerpt(&format!("{path}.source_id"), &entry.source_id)?;
					}
				}
			}
		}
		Ok(())
	}
}

fn validate_precedents(precedents: &PrecedentSet, sources: &BTreeSet<&str>) -> Result {
	count("precedents.items", precedents.items.len(), 1, 32)?;
	unique_ids(
		"precedents.items",
		precedents.items.iter().map(|item| item.id.as_str()),
	)?;

	let official = precedents
		.items
		.iter()
		.any(|item| item.outcome == PrecedentOutcome::OfficialAccountFell);
	let alternative = precedents
		.items
		.iter()
		.any(|item| item.outcome == PrecedentOutcome::AlternativeTheoryFell);
	let reason_field = "precedents.missing_direction_reason";
	match (
		official,
		alternative,
		precedents.missing_direction_reason.as_deref(),
	) {
		(true, true, None) => {}
		(true, true, Some(_)) => {
			return Err(InvalidField::new(
				reason_field,
				"both directions are present",
			));
		}
		(false, false, _) => {
			return Err(InvalidField::new(
				"precedents.items",
				"expected at least one precedent with a directional outcome",
			));
		}
		(_, _, Some(reason)) => plain_text(reason_field, reason, 500)?,
		(_, _, None) => {
			return Err(InvalidField::new(
				reason_field,
				"explain why one outcome direction is missing",
			));
		}
	}

	for (index, item) in precedents.items.iter().enumerate() {
		let path = format!("precedents.items[{index}]");
		plain_text(&format!("{path}.title"), &item.title, 160)?;
		plain_text(
			&format!("{path}.claimed_at_the_time"),
			&item.claimed_at_the_time,
			1000,
		)?;
		plain_text(
			&format!("{path}.what_turned_out"),
			&item.what_turned_out,
			1000,
		)?;
		if let Some(span) = &item.time_to_resolution
			&& !(span.min_days..=365_000).contains(&span.max_days)
		{
			return Err(InvalidField::new(
				format!("{path}.time_to_resolution.max_days"),
				"expected at least min_days and at most 365000 days",
			));
		}
		references(
			&format!("{path}.source_ids"),
			&item.source_ids,
			sources,
			true,
		)?;
	}
	Ok(())
}

fn validate_walkthrough(
	walkthrough: &Walkthrough,
	sources: &BTreeSet<&str>,
	claims: &BTreeSet<&str>,
	hypotheses: &BTreeSet<&str>,
) -> Result {
	plain_text("walkthrough.title", &walkthrough.title, 160)?;
	count("walkthrough.steps", walkthrough.steps.len(), 1, 32)?;
	unique_ids(
		"walkthrough.steps",
		walkthrough.steps.iter().map(|step| step.id.as_str()),
	)?;

	let mut duration = 0_u64;
	let mut points = 0;
	let mut marks = 0;
	let mut bytes = walkthrough.title.len();
	for (index, step) in walkthrough.steps.iter().enumerate() {
		let path = format!("walkthrough.steps[{index}]");
		validate_camera(&step.camera, &path)?;
		plain_text(&format!("{path}.caption"), &step.caption, 300)?;
		bytes += step.camera.place.label.len() + step.caption.len();

		references(
			&format!("{path}.visible_claim_ids"),
			&step.visible_claim_ids,
			claims,
			false,
		)?;
		references(
			&format!("{path}.hypothesis_ids"),
			&step.hypothesis_ids,
			hypotheses,
			false,
		)?;
		bytes += validate_narration(&step.narration, &path, sources, claims)?;

		if !(1000..=60_000).contains(&step.duration_ms) {
			return Err(InvalidField::new(
				format!("{path}.duration_ms"),
				"expected 1000 to 60000 milliseconds",
			));
		}
		duration += u64::from(step.duration_ms);

		count(&format!("{path}.paths"), step.paths.len(), 0, 8)?;
		for (index, track) in step.paths.iter().enumerate() {
			let path = format!("{path}.paths[{index}]");
			plain_text(&format!("{path}.label"), &track.label, 120)?;
			count(&format!("{path}.points"), track.points.len(), 2, 128)?;
			for (index, point) in track.points.iter().enumerate() {
				validate_globe_position(&format!("{path}.points[{index}]"), *point)?;
			}
			bytes += track.label.len();
			points += track.points.len();
		}

		count(&format!("{path}.marks"), step.marks.len(), 0, 16)?;
		for (index, mark) in step.marks.iter().enumerate() {
			let path = format!("{path}.marks[{index}]");
			plain_text(&format!("{path}.label"), &mark.label, 120)?;
			validate_globe_position(&format!("{path}.position"), mark.position)?;
			if let Some(radius) = mark.radius_m {
				number(&format!("{path}.radius_m"), radius, 1.0, 20_000_000.0)?;
			}
			bytes += mark.label.len();
		}
		marks += step.marks.len();
	}
	if duration > 600_000 || points > 512 || marks > 128 || bytes > 32 * 1024 {
		return Err(InvalidField::new(
			"walkthrough",
			"expected at most 10 minutes, 512 path points, 128 marks, and 32 KiB of text in total",
		));
	}
	Ok(())
}

fn validate_camera(camera: &WalkthroughCamera, path: &str) -> Result {
	camera.place.validate(&format!("{path}.camera.place"))?;
	plain_text(
		&format!("{path}.camera.place.label"),
		&camera.place.label,
		120,
	)?;
	number(
		&format!("{path}.camera.height_m"),
		camera.height_m,
		20.0,
		MAX_GLOBE_ALTITUDE_M,
	)?;
	number(
		&format!("{path}.camera.heading_deg"),
		camera.heading_deg,
		0.0,
		360.0,
	)?;
	number(
		&format!("{path}.camera.tilt_deg"),
		camera.tilt_deg,
		0.0,
		89.9,
	)
}

fn validate_narration(
	sentences: &[NarratedSentence],
	path: &str,
	sources: &BTreeSet<&str>,
	claims: &BTreeSet<&str>,
) -> Result<usize> {
	let mut bytes = 0;
	count(&format!("{path}.narration"), sentences.len(), 1, 12)?;
	for (index, sentence) in sentences.iter().enumerate() {
		let path = format!("{path}.narration[{index}]");
		plain_text(&format!("{path}.text"), &sentence.text, 600)?;
		references(
			&format!("{path}.claim_ids"),
			&sentence.claim_ids,
			claims,
			false,
		)?;
		references(
			&format!("{path}.source_ids"),
			&sentence.source_ids,
			sources,
			false,
		)?;
		if sentence.claim_ids.is_empty() && sentence.source_ids.is_empty() {
			return Err(InvalidField::new(
				path,
				"each sentence needs at least one claim or source citation",
			));
		}
		bytes += sentence.text.len();
	}
	Ok(bytes)
}

fn validate_globe_position(field: &str, pos: GlobePosition) -> Result {
	number(&format!("{field}.lat_deg"), pos.lat_deg, -90.0, 90.0)?;
	number(&format!("{field}.lon_deg"), pos.lon_deg, -180.0, 180.0)?;
	number(
		&format!("{field}.altitude_m"),
		pos.altitude_m,
		-500.0,
		MAX_GLOBE_ALTITUDE_M,
	)
}

fn plain_text(field: &str, value: &str, max: usize) -> Result {
	text(field, value, max)?;
	if value.chars().any(char::is_control) {
		return Err(InvalidField::new(
			field,
			"control characters are not allowed",
		));
	}
	Ok(())
}

fn validate_explainers(
	explainers: &[Explainer],
	sources: &BTreeSet<&str>,
	claims: &BTreeSet<&str>,
) -> Result {
	count("explainers", explainers.len(), 0, 8)?;
	unique_ids("explainers", explainers.iter().map(|item| item.id.as_str()))?;
	let mut total_bytes = 0;
	for (index, explainer) in explainers.iter().enumerate() {
		let path = format!("explainers[{index}]");
		plain_text(&format!("{path}.title"), &explainer.title, 160)?;
		plain_text(&format!("{path}.summary"), &explainer.summary, 320)?;
		references(
			&format!("{path}.claim_ids"),
			&explainer.claim_ids,
			claims,
			true,
		)?;
		references(
			&format!("{path}.source_ids"),
			&explainer.source_ids,
			sources,
			true,
		)?;
		text(
			&format!("{path}.body"),
			&explainer.body,
			MAX_EXPLAINER_BYTES,
		)?;
		total_bytes += explainer.body.len();
	}
	count("explainers", total_bytes, 0, MAX_EXPLAINERS_TOTAL_BYTES)
}
