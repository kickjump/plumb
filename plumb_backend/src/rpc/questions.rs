//! Public questions about places and answers from signed-in contributors.

#[cfg(feature = "server")]
use std::collections::HashMap;

#[cfg(feature = "server")]
use leptoskit::auth::SignedIn;
#[cfg(feature = "server")]
use leptoskit::db::Id;
#[cfg(feature = "server")]
use leptoskit::db::Json;
#[cfg(feature = "server")]
use leptoskit::db::Read;
#[cfg(feature = "server")]
use leptoskit::db::geo::Meters;
use leptoskit_rpc as rpc;
#[cfg(feature = "server")]
use plumb_db::Answer as AnswerRow;
#[cfg(feature = "server")]
use plumb_db::Case;
#[cfg(feature = "server")]
use plumb_db::CaseLink;
#[cfg(feature = "server")]
use plumb_db::NewAnswer;
#[cfg(feature = "server")]
use plumb_db::NewQuestion;
#[cfg(feature = "server")]
use plumb_db::Question as QuestionRow;
#[cfg(feature = "server")]
use plumb_db::ReadCase;
#[cfg(feature = "server")]
use plumb_db::User;
#[cfg(feature = "server")]
use plumb_shared::case::Place;
use plumb_shared::case::Point;
use plumb_shared::records::Answer;
use plumb_shared::records::AnswerContent;
use plumb_shared::records::NearbyQuestion;
use plumb_shared::records::Page;
use plumb_shared::records::PageRequest;
use plumb_shared::records::Question;
use plumb_shared::records::QuestionDetail;
use plumb_shared::records::QuestionInput;
#[cfg(feature = "server")]
use plumb_shared::validation;
use uuid::Uuid;

/// Maximum search radius in metres for nearby questions.
pub const MAX_RADIUS_M: f64 = 200_000.0;

/// Finds public questions at most radius_m from the point, nearest first.
#[rpc::api(tag = "questions")]
#[rpc::query]
pub async fn nearby_questions(
	cx: &rpc::QueryCx,
	point: Point,
	radius_m: f64,
	#[serde(default)] page: PageRequest,
) -> rpc::Result<Page<NearbyQuestion>> {
	point.validate("point").map_err(super::invalid)?;
	validation::number("radius_m", radius_m, 1.0, MAX_RADIUS_M).map_err(super::invalid)?;
	let (offset, limit) = page.window().map_err(super::invalid)?;
	let here = plumb_db::geography(point);
	let rows = QuestionRow::query()
		.filter(|row| row.location.within_distance(&here, Meters(radius_m)))
		.nearest(|row| row.location, &here)
		.with_distance()
		.limit(limit)
		.offset(offset)
		.all(cx.db())
		.await?;
	let page = super::page(page, rows);
	let case_ids: Vec<_> = page
		.items
		.iter()
		.filter_map(|(row, _)| row.case_id)
		.collect();
	let slugs = public_case_slugs(cx.db(), case_ids).await?;
	let mut items = Vec::with_capacity(page.items.len());

	for (row, distance) in page.items {
		let answer_count = AnswerRow::query()
			.filter(|answer| answer.question_id.eq(row.id))
			.count(cx.db())
			.await?;
		let case_slug = row.case_id.and_then(|id| slugs.get(&id).cloned());
		items.push(NearbyQuestion {
			question: to_question(row, case_slug),
			distance_m: distance.0,
			answer_count,
		});
	}

	Ok(Page {
		items,
		next_offset: page.next_offset,
	})
}

/// Gets a public question and a page of its answers.
#[rpc::api(tag = "questions")]
#[rpc::query]
pub async fn get_question(
	cx: &rpc::QueryCx,
	id: Uuid,
	#[serde(default)] page: PageRequest,
) -> rpc::Result<QuestionDetail> {
	let (offset, limit) = page.window().map_err(super::invalid)?;
	let row = find(cx.db(), id).await?;
	let answers = AnswerRow::query()
		.filter(|answer| answer.question_id.eq(row.id))
		.order_by(|answer| answer.created_at.desc())
		.order_by(|answer| answer.id.desc())
		.limit(limit)
		.offset(offset)
		.all(cx.db())
		.await?;
	let answers = super::page(page, answers);
	let author_ids: Vec<_> = answers
		.items
		.iter()
		.filter(|answer| answer.show_author)
		.map(|answer| Id::from_uuid(answer.author_id.uuid()))
		.collect();
	let names: HashMap<_, _> = if author_ids.is_empty() {
		HashMap::new()
	} else {
		User::query()
			.filter(|user| user.id.in_list(author_ids))
			.all(cx.db())
			.await?
			.into_iter()
			.map(|user| (user.id.uuid(), user.name))
			.collect()
	};
	let items = answers
		.items
		.into_iter()
		.map(|answer| {
			let name = if answer.show_author {
				names.get(&answer.author_id.uuid()).cloned()
			} else {
				None
			};
			to_answer(answer, name)
		})
		.collect();
	let case_slug = match row.case_id {
		Some(id) => public_case_slugs(cx.db(), vec![id]).await?.remove(&id),
		None => None,
	};

	Ok(QuestionDetail {
		question: to_question(row, case_slug),
		answers: Page {
			items,
			next_offset: answers.next_offset,
		},
	})
}

/// Posts a public question about the place described in the input.
#[rpc::api(tag = "questions")]
#[rpc::mutation]
pub async fn ask_question(cx: &rpc::MutationCx, input: QuestionInput) -> rpc::Result<Question> {
	let me = cx.get::<SignedIn>().ok_or_else(super::sign_in_required)?;
	validation::text("text", &input.text, 500).map_err(super::invalid)?;
	input.place.validate("place").map_err(super::invalid)?;

	let case_id = if let Some(slug) = &input.case_slug {
		validation::slug("case_slug", slug).map_err(super::invalid)?;
		let case = Case::query()
			.filter(|case| case.slug.eq(slug.as_str()) & case.public.eq(true))
			.shape::<ReadCase>()
			.first(cx.tx())
			.await?
			.ok_or_else(|| super::not_found("public case"))?;
		case.document.map_err(super::cases::case_read_error)?;
		Some(case.id)
	} else {
		None
	};

	let row = NewQuestion {
		author_id: me.account,
		text: input.text,
		location: plumb_db::geography(input.place.point),
		place_label: input.place.label,
		case_id,
	}
	.insert(cx.tx())
	.await?;

	Ok(to_question(row, input.case_slug))
}

/// Adds a measurement or document to a question. Name display is opt-in.
#[rpc::api(tag = "questions")]
#[rpc::mutation]
pub async fn answer_question(
	cx: &rpc::MutationCx,
	id: Uuid,
	content: AnswerContent,
	#[serde(default)] show_author: bool,
) -> rpc::Result<Answer> {
	let me = cx.get::<SignedIn>().ok_or_else(super::sign_in_required)?;
	validate_answer(&content).map_err(super::invalid)?;
	let question = find(cx.tx(), id).await?;
	let row = NewAnswer {
		author_id: me.account,
		question_id: question.id,
		content: Json(content),
		show_author,
	}
	.insert(cx.tx())
	.await?;
	let name = if show_author {
		User::find(cx.tx(), Id::from_uuid(me.account.uuid()))
			.await?
			.map(|user| user.name)
	} else {
		None
	};

	Ok(to_answer(row, name))
}

#[cfg(feature = "server")]
async fn find(db: &impl Read, id: Uuid) -> rpc::Result<QuestionRow> {
	QuestionRow::find(db, Id::from_uuid(id))
		.await?
		.ok_or_else(|| super::not_found("question"))
}

#[cfg(feature = "server")]
async fn public_case_slugs(
	db: &impl Read,
	ids: Vec<Id<Case>>,
) -> rpc::Result<HashMap<Id<Case>, String>> {
	if ids.is_empty() {
		return Ok(HashMap::new());
	}

	let cases = Case::query()
		.filter(|case| case.public.eq(true) & case.id.in_list(ids))
		.shape::<CaseLink>()
		.all(db)
		.await?;
	Ok(cases.into_iter().map(|case| (case.id, case.slug)).collect())
}

#[cfg(feature = "server")]
fn to_question(row: QuestionRow, case_slug: Option<String>) -> Question {
	Question {
		id: row.id.uuid(),
		content: QuestionInput {
			text: row.text,
			place: Place {
				label: row.place_label,
				point: plumb_db::point(&row.location),
			},
			case_slug,
		},
		created_at: row.created_at,
	}
}

#[cfg(feature = "server")]
fn to_answer(row: AnswerRow, author_name: Option<String>) -> Answer {
	Answer {
		id: row.id.uuid(),
		content: row.content.0,
		author_name,
		created_at: row.created_at,
	}
}

#[cfg(feature = "server")]
fn validate_answer(content: &AnswerContent) -> validation::Result {
	match content {
		AnswerContent::Measurement {
			value,
			unit,
			uncertainty,
			method,
		} => {
			validation::number("content.value", *value, -f64::MAX, f64::MAX)?;
			validation::number("content.uncertainty", *uncertainty, 0.0, f64::MAX)?;
			validation::text("content.unit", unit, 40)?;
			validation::text("content.method", method, 2000)
		}
		AnswerContent::Document { url, note } => {
			validation::web_url("content.url", url)?;
			validation::text("content.note", note, 2000)
		}
	}
}
