//! Semantic validation for version 2 case investigation sections.

use std::collections::BTreeMap;
use std::collections::BTreeSet;

use super::ActorEntity;
use super::Author;
use super::BenefitsLedger;
use super::CORPUS_PUBLICATION_NOTE;
use super::CaseAuthorship;
use super::CaseDocument;
use super::ContextCorpus;
use super::CorpusQuery;
use super::Explainer;
use super::Fit;
use super::GlobePosition;
use super::HypothesisLedger;
use super::LEDGER_EPISTEMIC_NOTE;
use super::OfficialAccountRef;
use super::PrecedentSelection;
use super::PrecedentSet;
use super::PublicationStatus;
use super::SearchArea;
use super::TimeRange;
use super::Walkthrough;
use super::WalkthroughStep;
use super::explainer_ui;
use super::validate::count;
use super::validate::references;
use super::validate::unique_ids;
use crate::validation::InvalidField;
use crate::validation::Result;
use crate::validation::number;
use crate::validation::optional_text;
use crate::validation::slug;
use crate::validation::text;
use crate::validation::web_url;

/// Maximum radius accepted for corpus spatial queries, matching `plumb_atlas::MAX_EVENT_RADIUS_KM`.
const MAX_CORPUS_RADIUS_KM: f64 = 20_050.0;
/// Maximum news query length in characters, matching `plumb_atlas::NEWS_QUERY_MAX_CHARS`.
const MAX_NEWS_QUERY_CHARS: usize = 120;
/// Maximum total duration of a walkthrough in milliseconds (10 minutes).
const MAX_WALKTHROUGH_DURATION_MS: u64 = 600_000;
/// Maximum total path vertices across all steps of a walkthrough.
const MAX_WALKTHROUGH_PATH_POINTS: usize = 512;
/// Maximum total marks across all steps of a walkthrough.
const MAX_WALKTHROUGH_MARKS: usize = 128;
/// Maximum combined text bytes across a walkthrough.
const MAX_WALKTHROUGH_TEXT_BYTES: usize = 32 * 1024;
/// Maximum altitude in metres for globe camera and overlay positions (100,000 km).
const MAX_GLOBE_ALTITUDE_M: f64 = 100_000_000.0;

/// Unnamed pronouns or vague collective labels refused as specific ledger actors.
const UNNAMED_COLLECTIVES: &[&str] = &[
	"they",
	"them",
	"those people",
	"the people",
	"people",
	"the public",
	"someone",
	"somebody",
	"anyone",
	"anybody",
	"everyone",
	"others",
	"unknown",
	"unnamed",
	"unspecified",
	"elites",
	"the elites",
	"globalists",
	"cabal",
	"the powers that be",
];

/// Disallowed URI schemes (case-insensitive) in walkthrough text.
const DISALLOWED_SCHEMES: &[&str] = &["javascript:", "vbscript:", "data:", "blob:", "file:"];

impl CaseDocument {
	pub(super) fn validate_sections(
		&self,
		sources: &BTreeSet<&str>,
		claims: &BTreeSet<&str>,
		hypotheses: &BTreeSet<&str>,
	) -> Result {
		if let Some(authorship) = &self.authorship {
			validate_authorship(authorship)?;
		}

		if let Some(ledger) = &self.ledger {
			validate_ledger(ledger, sources, hypotheses)?;
		}

		if let Some(precedents) = &self.precedents {
			validate_precedents(precedents, sources)?;
		}

		if let Some(corpus) = &self.corpus {
			validate_corpus(corpus)?;
		}

		if let Some(walkthrough) = &self.walkthrough {
			validate_walkthrough(self, walkthrough, sources, claims, hypotheses)?;
		}

		validate_explainers(&self.explainers, sources, claims)?;

		Ok(())
	}
}

// ---------------------------------------------------------------------------
// Rule 9: Authorship, review, and draft/published state
// ---------------------------------------------------------------------------

fn validate_authorship(authorship: &CaseAuthorship) -> Result {
	count("authorship.authors", authorship.authors.len(), 1, 16)?;

	let mut has_agent = false;
	let mut agent_names = Vec::new();

	for (index, author) in authorship.authors.iter().enumerate() {
		let path = format!("authorship.authors[{index}]");
		match author {
			Author::Person { name } => text(&format!("{path}.name"), name, 160)?,
			Author::Agent { name, model } => {
				text(&format!("{path}.name"), name, 160)?;
				text(&format!("{path}.model"), model, 160)?;
				has_agent = true;
				agent_names.push(name.trim().to_ascii_lowercase());
				agent_names.push(model.trim().to_ascii_lowercase());
			}
		}
	}

	if let Some(review) = &authorship.review {
		text("authorship.review.reviewer", &review.reviewer, 160)?;
		optional_text("authorship.review.note", review.note.as_deref(), 500)?;
		let reviewer_norm = review.reviewer.trim().to_ascii_lowercase();
		if agent_names.iter().any(|agent| agent == &reviewer_norm) {
			return Err(InvalidField::new(
				"authorship.review.reviewer",
				"human reviewer cannot be one of the authoring agents",
			));
		}
	}

	if let PublicationStatus::Published {
		published_by,
		published_at,
	} = &authorship.publication
	{
		text("authorship.publication.published_by", published_by, 160)?;
		let publisher_norm = published_by.trim().to_ascii_lowercase();
		if agent_names.iter().any(|agent| agent == &publisher_norm) {
			return Err(InvalidField::new(
				"authorship.publication.published_by",
				"an agent cannot publish its own draft; a person must publish it",
			));
		}

		if has_agent {
			let Some(review) = &authorship.review else {
				return Err(InvalidField::new(
					"authorship.publication",
					"an agent-drafted case remains a draft until a person reviews and publishes it",
				));
			};

			if *published_at < review.reviewed_at {
				return Err(InvalidField::new(
					"authorship.publication.published_at",
					"precedes human review",
				));
			}
		}
	}

	Ok(())
}

// ---------------------------------------------------------------------------
// Rules 1, 2, 3: Who-benefits ledger
// ---------------------------------------------------------------------------

fn validate_ledger(
	ledger: &BenefitsLedger,
	sources: &BTreeSet<&str>,
	hypotheses: &BTreeSet<&str>,
) -> Result {
	if ledger.epistemic_note != LEDGER_EPISTEMIC_NOTE {
		return Err(InvalidField::new(
			"ledger.epistemic_note",
			format!("must match the exact epistemic notice: {LEDGER_EPISTEMIC_NOTE}"),
		));
	}

	if hypotheses.is_empty() {
		return Err(InvalidField::new(
			"ledger.by_hypothesis",
			"a who-benefits ledger requires at least one hypothesis",
		));
	}

	match &ledger.official_account {
		OfficialAccountRef::Included { hypothesis_id } => {
			if !hypotheses.contains(hypothesis_id.as_str()) {
				return Err(InvalidField::new(
					"ledger.official_account.hypothesis_id",
					"unknown hypothesis reference",
				));
			}
		}
		OfficialAccountRef::Missing { reason } => {
			text("ledger.official_account.reason", reason, 500)?;
		}
	}

	count("ledger.actors", ledger.actors.len(), 0, 64)?;
	let actor_ids = validate_ledger_actors(ledger, sources)?;

	if ledger.by_hypothesis.len() != hypotheses.len()
		|| !ledger
			.by_hypothesis
			.keys()
			.all(|key| hypotheses.contains(key.as_str()))
	{
		return Err(InvalidField::new(
			"ledger.by_hypothesis",
			"expected exactly one ledger section (documented or missing) for each hypothesis",
		));
	}

	validate_ledger_by_hypothesis(ledger, &actor_ids, sources)
}

fn validate_ledger_actors<'a>(
	ledger: &'a BenefitsLedger,
	sources: &BTreeSet<&str>,
) -> Result<BTreeSet<&'a str>> {
	let actor_ids = unique_ids(
		"ledger.actors",
		ledger.actors.iter().map(|actor| actor.id.as_str()),
	)?;

	for (index, actor) in ledger.actors.iter().enumerate() {
		let path = format!("ledger.actors[{index}]");
		text(&format!("{path}.name"), &actor.name, 160)?;
		if is_unnamed_collective(&actor.name) {
			return Err(InvalidField::new(
				format!("{path}.name"),
				"expected a specific named state, organisation, office, or public person, not an unnamed collective",
			));
		}

		match &actor.entity {
			ActorEntity::State | ActorEntity::Organisation => {}
			ActorEntity::Office {
				institution,
				holder,
			} => {
				text(&format!("{path}.entity.institution"), institution, 160)?;
				optional_text(&format!("{path}.entity.holder"), holder.as_deref(), 160)?;
			}
			ActorEntity::PublicPerson {
				public_role,
				affiliation,
			} => {
				text(&format!("{path}.entity.public_role"), public_role, 160)?;
				optional_text(
					&format!("{path}.entity.affiliation"),
					affiliation.as_deref(),
					160,
				)?;
			}
		}

		references(
			&format!("{path}.source_ids"),
			&actor.source_ids,
			sources,
			true,
		)?;
	}

	Ok(actor_ids)
}

fn validate_ledger_by_hypothesis(
	ledger: &BenefitsLedger,
	actor_ids: &BTreeSet<&str>,
	sources: &BTreeSet<&str>,
) -> Result {
	for (hyp_id, section) in &ledger.by_hypothesis {
		let path = format!("ledger.by_hypothesis.{hyp_id}");
		match section {
			HypothesisLedger::Missing { reason } => {
				text(&format!("{path}.reason"), reason, 500)?;
			}
			HypothesisLedger::Documented { entries } => {
				count(&format!("{path}.entries"), entries.len(), 1, 32)?;
				for (entry_idx, entry) in entries.iter().enumerate() {
					let entry_path = format!("{path}.entries[{entry_idx}]");
					if !actor_ids.contains(entry.actor_id.as_str()) {
						return Err(InvalidField::new(
							format!("{entry_path}.actor_id"),
							"unknown actor reference",
						));
					}
					text(&format!("{entry_path}.summary"), &entry.summary, 600)?;
					references(
						&format!("{entry_path}.source_ids"),
						&entry.source_ids,
						sources,
						true,
					)?;
				}
			}
		}
	}

	Ok(())
}

fn is_unnamed_collective(name: &str) -> bool {
	let normalized = name
		.split_whitespace()
		.collect::<Vec<_>>()
		.join(" ")
		.to_ascii_lowercase();
	UNNAMED_COLLECTIVES.contains(&normalized.as_str())
}

// ---------------------------------------------------------------------------
// Rule 4: Precedents in both directions
// ---------------------------------------------------------------------------

fn validate_precedents(precedents: &PrecedentSet, sources: &BTreeSet<&str>) -> Result {
	match &precedents.selection {
		PrecedentSelection::Illustrative { criterion } => {
			text("precedents.selection.criterion", criterion, 1000)?;
			if contains_rate_claim(criterion) {
				return Err(InvalidField::new(
					"precedents.selection.criterion",
					"illustrative precedents cannot present a percentage or rate; use an exhaustive selection with an inclusion rule",
				));
			}
		}
		PrecedentSelection::Exhaustive {
			inclusion_rule,
			rate_note,
		} => {
			text("precedents.selection.inclusion_rule", inclusion_rule, 1000)?;
			optional_text("precedents.selection.rate_note", rate_note.as_deref(), 500)?;
		}
	}

	count("precedents.items", precedents.items.len(), 1, 32)?;
	unique_ids(
		"precedents.items",
		precedents.items.iter().map(|item| item.id.as_str()),
	)?;

	for (index, item) in precedents.items.iter().enumerate() {
		let path = format!("precedents.items[{index}]");
		text(&format!("{path}.title"), &item.title, 160)?;
		text(
			&format!("{path}.claimed_at_the_time"),
			&item.claimed_at_the_time,
			1000,
		)?;
		text(
			&format!("{path}.what_turned_out"),
			&item.what_turned_out,
			1000,
		)?;

		let span = &item.time_to_resolution;
		if span.max_days < span.min_days {
			return Err(InvalidField::new(
				format!("{path}.time_to_resolution.max_days"),
				"precedes min_days",
			));
		}
		if span.max_days > 365_000 {
			return Err(InvalidField::new(
				format!("{path}.time_to_resolution.max_days"),
				"expected at most 365000 days",
			));
		}
		text(&format!("{path}.time_to_resolution.note"), &span.note, 300)?;
		references(
			&format!("{path}.source_ids"),
			&item.source_ids,
			sources,
			true,
		)?;
	}

	Ok(())
}

/// Detects explicit percentage or fraction rate claims (`80%`, `80 percent`, `4 out of 5`).
fn contains_rate_claim(value: &str) -> bool {
	let lower = value.to_ascii_lowercase();
	let bytes = lower.as_bytes();

	for (index, &byte) in bytes.iter().enumerate() {
		if byte == b'%' {
			let before = lower[..index].trim_end();
			if before
				.bytes()
				.next_back()
				.is_some_and(|b| b.is_ascii_digit())
			{
				return true;
			}
		}
	}

	let tokens: Vec<&str> = lower
		.split(|c: char| !c.is_ascii_alphanumeric())
		.filter(|tok| !tok.is_empty())
		.collect();

	for window in tokens.windows(2) {
		if window[0].bytes().all(|b| b.is_ascii_digit()) && window[1] == "percent" {
			return true;
		}
	}
	for window in tokens.windows(3) {
		if window[0].bytes().all(|b| b.is_ascii_digit())
			&& window[1] == "per"
			&& window[2] == "cent"
		{
			return true;
		}
	}
	for window in tokens.windows(4) {
		if window[0].bytes().all(|b| b.is_ascii_digit())
			&& window[1] == "out"
			&& window[2] == "of"
			&& window[3].bytes().all(|b| b.is_ascii_digit())
		{
			return true;
		}
	}

	false
}

// ---------------------------------------------------------------------------
// Rule 5: Corpus of atlas queries and pinned items
// ---------------------------------------------------------------------------

fn validate_corpus(corpus: &ContextCorpus) -> Result {
	count("corpus.queries", corpus.queries.len(), 1, 24)?;

	let mut seen_ids = BTreeSet::new();
	let mut event_query_ids = BTreeSet::new();
	let mut news_query_ids = BTreeSet::new();

	for (index, query) in corpus.queries.iter().enumerate() {
		let path = format!("corpus.queries[{index}]");
		match query {
			CorpusQuery::Events {
				id,
				time,
				area,
				event_kinds,
				source_slug,
				note,
			} => {
				register_query_id(&path, id, &mut seen_ids, &mut event_query_ids)?;
				validate_time_range(&format!("{path}.time"), *time)?;
				if let Some(area) = area {
					validate_search_area(&format!("{path}.area"), area)?;
				}
				count(&format!("{path}.event_kinds"), event_kinds.len(), 0, 10)?;
				let mut seen_kinds = BTreeSet::new();
				for (kind_idx, kind) in event_kinds.iter().enumerate() {
					if !seen_kinds.insert(*kind) {
						return Err(InvalidField::new(
							format!("{path}.event_kinds[{kind_idx}]"),
							"duplicate event kind",
						));
					}
				}
				if let Some(source) = source_slug {
					slug(&format!("{path}.source_slug"), source)?;
				}
				optional_text(&format!("{path}.note"), note.as_deref(), 400)?;
			}
			CorpusQuery::News {
				id,
				subject,
				time,
				area,
				note,
			} => {
				register_query_id(&path, id, &mut seen_ids, &mut news_query_ids)?;
				validate_news_subject(&format!("{path}.subject"), subject)?;
				validate_time_range(&format!("{path}.time"), *time)?;
				if let Some(area) = area {
					validate_search_area(&format!("{path}.area"), area)?;
				}
				optional_text(&format!("{path}.note"), note.as_deref(), 400)?;
			}
		}
	}

	validate_pinned_events(corpus, &event_query_ids)?;
	validate_pinned_publications(corpus, &news_query_ids)?;

	let has_news = !news_query_ids.is_empty() || !corpus.pinned_publications.is_empty();
	match (has_news, corpus.publication_note.as_deref()) {
		(true, Some(note)) if note == CORPUS_PUBLICATION_NOTE => {}
		(true, _) => {
			return Err(InvalidField::new(
				"corpus.publication_note",
				format!(
					"news queries and pinned publications require the exact notice: {CORPUS_PUBLICATION_NOTE}"
				),
			));
		}
		(false, Some(note)) if note != CORPUS_PUBLICATION_NOTE => {
			return Err(InvalidField::new(
				"corpus.publication_note",
				format!("when present, must match: {CORPUS_PUBLICATION_NOTE}"),
			));
		}
		(false, _) => {}
	}

	Ok(())
}

fn register_query_id<'a>(
	path: &str,
	id: &'a str,
	seen_all: &mut BTreeSet<&'a str>,
	bucket: &mut BTreeSet<&'a str>,
) -> Result {
	let id_path = format!("{path}.id");
	slug(&id_path, id)?;
	if !seen_all.insert(id) {
		return Err(InvalidField::new(id_path, "duplicate ID"));
	}
	bucket.insert(id);
	Ok(())
}

fn validate_time_range(field: &str, range: TimeRange) -> Result {
	if range.end < range.start {
		return Err(InvalidField::new(
			format!("{field}.end"),
			"precedes the start",
		));
	}
	Ok(())
}

fn validate_search_area(field: &str, area: &SearchArea) -> Result {
	area.place.validate(&format!("{field}.place"))?;
	number(
		&format!("{field}.radius_km"),
		area.radius_km,
		0.001,
		MAX_CORPUS_RADIUS_KM,
	)
}

fn validate_news_subject(field: &str, subject: &str) -> Result {
	let trimmed = subject.trim();
	let chars = trimmed.chars().count();
	if trimmed.is_empty() || chars > MAX_NEWS_QUERY_CHARS || subject.chars().any(char::is_control) {
		return Err(InvalidField::new(
			field,
			format!("expected 1 to {MAX_NEWS_QUERY_CHARS} characters without control characters"),
		));
	}
	Ok(())
}

fn validate_pinned_events(corpus: &ContextCorpus, event_query_ids: &BTreeSet<&str>) -> Result {
	count("corpus.pinned_events", corpus.pinned_events.len(), 0, 64)?;
	let mut seen = BTreeSet::new();

	for (index, item) in corpus.pinned_events.iter().enumerate() {
		let path = format!("corpus.pinned_events[{index}]");
		slug(&format!("{path}.source_slug"), &item.source_slug)?;
		no_control_text(
			&format!("{path}.source_event_id"),
			&item.source_event_id,
			200,
		)?;

		if !seen.insert((item.source_slug.as_str(), item.source_event_id.as_str())) {
			return Err(InvalidField::new(
				format!("{path}.source_event_id"),
				"duplicate pinned event",
			));
		}

		if let Some(url) = &item.url {
			web_url(&format!("{path}.url"), url)?;
		}

		if let Some(query_id) = &item.query_id
			&& !event_query_ids.contains(query_id.as_str())
		{
			return Err(InvalidField::new(
				format!("{path}.query_id"),
				"expected the ID of an events query in corpus.queries",
			));
		}

		text(&format!("{path}.note"), &item.note, 400)?;
	}

	Ok(())
}

fn validate_pinned_publications(corpus: &ContextCorpus, news_query_ids: &BTreeSet<&str>) -> Result {
	count(
		"corpus.pinned_publications",
		corpus.pinned_publications.len(),
		0,
		64,
	)?;
	let mut seen_ids = BTreeSet::new();
	let mut seen_urls = BTreeSet::new();

	for (index, item) in corpus.pinned_publications.iter().enumerate() {
		let path = format!("corpus.pinned_publications[{index}]");
		slug(&format!("{path}.source_slug"), &item.source_slug)?;
		no_control_text(&format!("{path}.atlas_item_id"), &item.atlas_item_id, 255)?;

		if !seen_ids.insert((item.source_slug.as_str(), item.atlas_item_id.as_str())) {
			return Err(InvalidField::new(
				format!("{path}.atlas_item_id"),
				"duplicate pinned publication",
			));
		}

		web_url(&format!("{path}.url"), &item.url)?;
		if !seen_urls.insert(item.url.as_str()) {
			return Err(InvalidField::new(
				format!("{path}.url"),
				"duplicate pinned publication URL",
			));
		}

		text(&format!("{path}.publisher"), &item.publisher, 200)?;
		text(&format!("{path}.headline"), &item.headline, 300)?;

		if let Some(query_id) = &item.query_id
			&& !news_query_ids.contains(query_id.as_str())
		{
			return Err(InvalidField::new(
				format!("{path}.query_id"),
				"expected the ID of a news query in corpus.queries",
			));
		}

		text(&format!("{path}.note"), &item.note, 400)?;
	}

	Ok(())
}

fn no_control_text(field: &str, value: &str, max: usize) -> Result {
	text(field, value, max)?;
	if value.chars().any(char::is_control) {
		return Err(InvalidField::new(
			field,
			"control characters are not allowed",
		));
	}
	Ok(())
}

// ---------------------------------------------------------------------------
// Rules 6 & 7: Narrated walkthrough
// ---------------------------------------------------------------------------

struct WalkthroughTotals {
	duration_ms: u64,
	path_points: usize,
	marks: usize,
	text_bytes: usize,
}

fn validate_walkthrough(
	document: &CaseDocument,
	walkthrough: &Walkthrough,
	sources: &BTreeSet<&str>,
	claims: &BTreeSet<&str>,
	hypotheses: &BTreeSet<&str>,
) -> Result {
	safe_walkthrough_text("walkthrough.title", &walkthrough.title, 160)?;
	count("walkthrough.steps", walkthrough.steps.len(), 1, 32)?;
	unique_ids(
		"walkthrough.steps",
		walkthrough.steps.iter().map(|step| step.id.as_str()),
	)?;

	let mut totals = WalkthroughTotals {
		duration_ms: 0,
		path_points: 0,
		marks: 0,
		text_bytes: walkthrough.title.len(),
	};
	let mut presented_hypotheses: BTreeMap<&str, usize> = BTreeMap::new();
	let mut covered_evidence: BTreeSet<usize> = BTreeSet::new();

	for (index, step) in walkthrough.steps.iter().enumerate() {
		validate_walkthrough_step(
			document,
			step,
			index,
			sources,
			claims,
			hypotheses,
			&mut totals,
			&mut presented_hypotheses,
			&mut covered_evidence,
		)?;
	}

	if totals.text_bytes > MAX_WALKTHROUGH_TEXT_BYTES {
		return Err(InvalidField::new(
			"walkthrough",
			format!("combined walkthrough text exceeds {MAX_WALKTHROUGH_TEXT_BYTES} bytes"),
		));
	}

	// Rule 7: every presented hypothesis must cover all evidence marked `does_not_fit`.
	for (hyp_id, first_step) in presented_hypotheses {
		for (ev_idx, evidence) in document.evidence.iter().enumerate() {
			if evidence.fits.get(hyp_id) == Some(&Fit::DoesNotFit)
				&& !covered_evidence.contains(&ev_idx)
			{
				return Err(InvalidField::new(
					format!("walkthrough.steps[{first_step}].hypothesis_ids"),
					format!(
						"presents hypothesis `{hyp_id}` without covering contrary evidence[{ev_idx}]"
					),
				));
			}
		}
	}

	Ok(())
}

#[expect(
	clippy::too_many_arguments,
	reason = "internal step validator accumulates cross-step totals and Rule 7 coverage"
)]
fn validate_walkthrough_step<'a>(
	document: &CaseDocument,
	step: &'a WalkthroughStep,
	index: usize,
	sources: &BTreeSet<&str>,
	claims: &BTreeSet<&str>,
	hypotheses: &BTreeSet<&str>,
	totals: &mut WalkthroughTotals,
	presented_hypotheses: &mut BTreeMap<&'a str, usize>,
	covered_evidence: &mut BTreeSet<usize>,
) -> Result {
	let path = format!("walkthrough.steps[{index}]");
	validate_walkthrough_camera(step, &path)?;

	references(
		&format!("{path}.visible_claim_ids"),
		&step.visible_claim_ids,
		claims,
		false,
	)?;
	validate_walkthrough_overlays(step, &path, totals)?;

	safe_walkthrough_text(&format!("{path}.caption"), &step.caption, 300)?;
	safe_walkthrough_text(&format!("{path}.narration.text"), &step.narration.text, 600)?;
	totals.text_bytes +=
		step.camera.place.label.len() + step.caption.len() + step.narration.text.len();

	references(
		&format!("{path}.narration.claim_ids"),
		&step.narration.claim_ids,
		claims,
		false,
	)?;
	references(
		&format!("{path}.narration.source_ids"),
		&step.narration.source_ids,
		sources,
		false,
	)?;
	if step.narration.claim_ids.is_empty() && step.narration.source_ids.is_empty() {
		return Err(InvalidField::new(
			format!("{path}.narration"),
			"every narrated line must cite at least one claim_id or source_id",
		));
	}

	if !(1_000..=60_000).contains(&step.duration_ms) {
		return Err(InvalidField::new(
			format!("{path}.duration_ms"),
			"expected a duration between 1000 and 60000 milliseconds",
		));
	}
	totals.duration_ms += u64::from(step.duration_ms);
	if totals.duration_ms > MAX_WALKTHROUGH_DURATION_MS {
		return Err(InvalidField::new(
			format!("{path}.duration_ms"),
			format!("total walkthrough duration exceeds {MAX_WALKTHROUGH_DURATION_MS} ms"),
		));
	}

	references(
		&format!("{path}.hypothesis_ids"),
		&step.hypothesis_ids,
		hypotheses,
		false,
	)?;
	for hyp_id in &step.hypothesis_ids {
		presented_hypotheses.entry(hyp_id.as_str()).or_insert(index);
	}

	validate_step_evidence(document, step, &path, covered_evidence)
}

fn validate_walkthrough_camera(step: &WalkthroughStep, path: &str) -> Result {
	step.camera
		.place
		.validate(&format!("{path}.camera.place"))?;
	safe_walkthrough_text(
		&format!("{path}.camera.place.label"),
		&step.camera.place.label,
		120,
	)?;
	number(
		&format!("{path}.camera.height_m"),
		step.camera.height_m,
		20.0,
		MAX_GLOBE_ALTITUDE_M,
	)?;
	number(
		&format!("{path}.camera.heading_deg"),
		step.camera.heading_deg,
		0.0,
		360.0,
	)?;
	number(
		&format!("{path}.camera.tilt_deg"),
		step.camera.tilt_deg,
		0.0,
		89.9,
	)
}

fn validate_walkthrough_overlays(
	step: &WalkthroughStep,
	path: &str,
	totals: &mut WalkthroughTotals,
) -> Result {
	count(&format!("{path}.paths"), step.paths.len(), 0, 8)?;
	for (p_idx, track) in step.paths.iter().enumerate() {
		let p_path = format!("{path}.paths[{p_idx}]");
		safe_walkthrough_text(&format!("{p_path}.label"), &track.label, 120)?;
		totals.text_bytes += track.label.len();
		count(&format!("{p_path}.points"), track.points.len(), 2, 128)?;
		totals.path_points += track.points.len();
		if totals.path_points > MAX_WALKTHROUGH_PATH_POINTS {
			return Err(InvalidField::new(
				format!("{p_path}.points"),
				format!("walkthrough exceeds {MAX_WALKTHROUGH_PATH_POINTS} total path points"),
			));
		}
		for (pt_idx, pt) in track.points.iter().enumerate() {
			validate_globe_position(&format!("{p_path}.points[{pt_idx}]"), *pt)?;
		}
	}

	count(&format!("{path}.marks"), step.marks.len(), 0, 16)?;
	totals.marks += step.marks.len();
	if totals.marks > MAX_WALKTHROUGH_MARKS {
		return Err(InvalidField::new(
			format!("{path}.marks"),
			format!("walkthrough exceeds {MAX_WALKTHROUGH_MARKS} total marks"),
		));
	}
	for (m_idx, mark) in step.marks.iter().enumerate() {
		let m_path = format!("{path}.marks[{m_idx}]");
		safe_walkthrough_text(&format!("{m_path}.label"), &mark.label, 120)?;
		totals.text_bytes += mark.label.len();
		validate_globe_position(&format!("{m_path}.position"), mark.position)?;
		if let Some(radius) = mark.radius_m {
			number(&format!("{m_path}.radius_m"), radius, 1.0, 20_000_000.0)?;
		}
	}

	Ok(())
}

fn validate_step_evidence(
	document: &CaseDocument,
	step: &WalkthroughStep,
	path: &str,
	covered_evidence: &mut BTreeSet<usize>,
) -> Result {
	count(
		&format!("{path}.evidence_indices"),
		step.evidence_indices.len(),
		0,
		document.evidence.len(),
	)?;
	let mut seen = BTreeSet::new();
	for (ev_pos, &ev_idx) in step.evidence_indices.iter().enumerate() {
		let ev_path = format!("{path}.evidence_indices[{ev_pos}]");
		let Some(evidence) = document.evidence.get(ev_idx) else {
			return Err(InvalidField::new(ev_path, "evidence index out of bounds"));
		};
		if !seen.insert(ev_idx) {
			return Err(InvalidField::new(ev_path, "duplicate evidence index"));
		}
		let cites_evidence_source = evidence
			.source_ids
			.iter()
			.any(|src| step.narration.source_ids.contains(src));
		if !cites_evidence_source {
			return Err(InvalidField::new(
				ev_path,
				format!(
					"step claims to cover evidence[{ev_idx}] without citing any of its sources in narration.source_ids"
				),
			));
		}
		covered_evidence.insert(ev_idx);
	}
	Ok(())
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

/// Validates walkthrough text as pure plain text: no control characters, no HTML/XML
/// markup, no Markdown images, no disallowed URI schemes, and any embedded `://` URL
/// must be an ordinary HTTP(S) web address.
fn safe_walkthrough_text(field: &str, value: &str, max: usize) -> Result {
	no_control_text(field, value, max)?;

	let bytes = value.as_bytes();
	for (idx, &byte) in bytes.iter().enumerate() {
		if byte == b'<'
			&& let Some(&next) = bytes.get(idx + 1)
			&& (next.is_ascii_alphabetic() || matches!(next, b'/' | b'!' | b'?'))
		{
			return Err(InvalidField::new(
				field,
				"markup and HTML tags are not allowed in walkthrough text",
			));
		}
	}

	if let Some(img_pos) = value.find("![")
		&& value[img_pos + 2..].contains("](")
	{
		return Err(InvalidField::new(
			field,
			"remote images and Markdown image syntax are not allowed in walkthrough text",
		));
	}

	for (idx, _) in value.char_indices() {
		let prev_alnum = value[..idx]
			.chars()
			.next_back()
			.is_some_and(char::is_alphanumeric);
		if !prev_alnum {
			let tail = &value[idx..];
			if DISALLOWED_SCHEMES.iter().any(|scheme| {
				tail.len() >= scheme.len()
					&& tail.is_char_boundary(scheme.len())
					&& tail[..scheme.len()].eq_ignore_ascii_case(scheme)
			}) {
				return Err(InvalidField::new(
					field,
					"disallowed URI scheme in walkthrough text",
				));
			}
		}
	}

	let mut search_from = 0;
	while let Some(rel) = value[search_from..].find("://") {
		let sep = search_from + rel;
		let scheme_start = value[..sep]
			.rfind(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')))
			.map_or(0, |pos| pos + 1);
		let end = value[sep + 3..]
			.find(|c: char| {
				c.is_whitespace() || matches!(c, ')' | ']' | '"' | '\'' | '>' | ',' | ';')
			})
			.map_or(value.len(), |pos| sep + 3 + pos);
		let candidate = value[scheme_start..end].trim_end_matches('.');
		web_url(field, candidate)?;
		search_from = end;
	}

	Ok(())
}

// ---------------------------------------------------------------------------
// Rule 8: Agent-written explainers (`leptoskit_agent_ui`)
// ---------------------------------------------------------------------------

fn validate_explainers(
	explainers: &[Explainer],
	sources: &BTreeSet<&str>,
	claims: &BTreeSet<&str>,
) -> Result {
	count("explainers", explainers.len(), 0, 8)?;
	unique_ids("explainers", explainers.iter().map(|item| item.id.as_str()))?;

	let mut total_bytes = 0_usize;

	for (index, explainer) in explainers.iter().enumerate() {
		let path = format!("explainers[{index}]");
		text(&format!("{path}.title"), &explainer.title, 160)?;
		text(&format!("{path}.summary"), &explainer.summary, 320)?;
		if explainer.summary.contains(['\r', '\n']) {
			return Err(InvalidField::new(
				format!("{path}.summary"),
				"expected a single line",
			));
		}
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
		explainer_ui::validate_body(&format!("{path}.body"), &explainer.body)?;
		total_bytes += explainer.body.len();
		if total_bytes > explainer_ui::MAX_EXPLAINERS_TOTAL_BYTES {
			return Err(InvalidField::new(
				format!("{path}.body"),
				format!(
					"combined explainers exceed {} bytes",
					explainer_ui::MAX_EXPLAINERS_TOTAL_BYTES
				),
			));
		}
	}

	Ok(())
}
