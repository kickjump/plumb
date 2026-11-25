//! Saves and reads an account's private clips.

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
use leptoskit_rpc as rpc;
#[cfg(feature = "server")]
use plumb_db::Case;
#[cfg(feature = "server")]
use plumb_db::CaseLink;
#[cfg(feature = "server")]
use plumb_db::Clip as ClipRow;
#[cfg(feature = "server")]
use plumb_db::NewClip;
use plumb_shared::records::Clip;
use plumb_shared::records::ClipChanges;
use plumb_shared::records::ClipCollection;
use plumb_shared::records::ClipInput;
use plumb_shared::records::Page;
use plumb_shared::records::PageRequest;
#[cfg(feature = "server")]
use plumb_shared::records::TextChange;
#[cfg(feature = "server")]
use plumb_shared::validation;
use uuid::Uuid;

/// Lists the signed-in person's clips, newest first, optionally in one collection.
#[rpc::api(tag = "clips")]
#[rpc::query]
pub async fn list_clips(
	cx: &rpc::QueryCx,
	collection: Option<ClipCollection>,
	#[serde(default)] page: PageRequest,
) -> rpc::Result<Page<Clip>> {
	cx.get::<SignedIn>().ok_or_else(super::sign_in_required)?;
	let (offset, limit) = page.window().map_err(super::invalid)?;
	let mut query = ClipRow::query();
	query = match collection {
		None => query,
		Some(ClipCollection::Unfiled) => query.filter(|clip| clip.collection.is_null()),
		Some(ClipCollection::Named { name }) => {
			validation::text("collection.name", &name, 80).map_err(super::invalid)?;
			query.filter(|clip| clip.collection.eq(Some(name)))
		}
	};

	let rows = query
		.order_by(|clip| clip.created_at.desc())
		.order_by(|clip| clip.id.desc())
		.limit(limit)
		.offset(offset)
		.all(cx.db())
		.await?;
	let page = super::page(page, rows);
	let case_ids: Vec<_> = page.items.iter().filter_map(|clip| clip.case_id).collect();
	let slugs: HashMap<_, _> = if case_ids.is_empty() {
		HashMap::new()
	} else {
		Case::query()
			.filter(|case| case.id.in_list(case_ids))
			.shape::<CaseLink>()
			.all(cx.db())
			.await?
			.into_iter()
			.map(|case| (case.id, case.slug))
			.collect()
	};

	let items = page
		.items
		.into_iter()
		.map(|row| {
			let slug = row.case_id.and_then(|id| slugs.get(&id).cloned());
			to_clip(row, slug)
		})
		.collect();

	Ok(Page {
		items,
		next_offset: page.next_offset,
	})
}

/// Gets a clip belonging to the signed-in person.
#[rpc::api(tag = "clips")]
#[rpc::query]
pub async fn get_clip(cx: &rpc::QueryCx, id: Uuid) -> rpc::Result<Clip> {
	cx.get::<SignedIn>().ok_or_else(super::sign_in_required)?;
	let row = find(cx.db(), id).await?;
	with_case(cx.db(), row).await
}

/// Saves a link, with any selected text and note, to the caller's inbox.
#[rpc::api(tag = "clips")]
#[rpc::mutation]
pub async fn save_clip(cx: &rpc::MutationCx, input: ClipInput) -> rpc::Result<Clip> {
	let me = cx.get::<SignedIn>().ok_or_else(super::sign_in_required)?;
	validate(&input).map_err(super::invalid)?;
	let row = NewClip {
		owner_id: me.account,
		url: input.url,
		title: input.title,
		site: input.site,
		author: input.author,
		published_at: input.published_at,
		quote: input.quote,
		note: input.note,
		origin: Json(input.origin),
		collection: input.collection,
		case_id: None,
	}
	.insert(cx.tx())
	.await?;

	Ok(to_clip(row, None))
}

/// Changes the note or collection of a clip belonging to the signed-in person.
#[rpc::api(tag = "clips")]
#[rpc::mutation]
pub async fn update_clip(
	cx: &rpc::MutationCx,
	id: Uuid,
	changes: ClipChanges,
) -> rpc::Result<Clip> {
	cx.get::<SignedIn>().ok_or_else(super::sign_in_required)?;
	let mut row = find(cx.tx(), id).await?;
	row.note = apply_change("note", row.note, changes.note, 2000)?;
	row.collection = apply_change("collection", row.collection, changes.collection, 80)?;
	row.save(cx.tx()).await?;
	with_case(cx.tx(), row).await
}

/// Deletes a clip belonging to the signed-in person.
#[rpc::api(tag = "clips")]
#[rpc::mutation]
pub async fn delete_clip(cx: &rpc::MutationCx, id: Uuid) -> rpc::Result<()> {
	cx.get::<SignedIn>().ok_or_else(super::sign_in_required)?;
	let count = ClipRow::query()
		.filter(|clip| clip.id.eq(Id::from_uuid(id)))
		.destroy(cx.tx())
		.await?;

	if count == 0 {
		return Err(super::not_found("clip"));
	}

	Ok(())
}

#[cfg(feature = "server")]
fn validate(input: &ClipInput) -> validation::Result {
	validation::web_url("url", &input.url)?;
	validation::text("title", &input.title, 300)?;
	validation::optional_text("site", input.site.as_deref(), 160)?;
	validation::optional_text("author", input.author.as_deref(), 160)?;
	validation::optional_text("quote", input.quote.as_deref(), 5000)?;
	validation::optional_text("note", input.note.as_deref(), 2000)?;
	validation::optional_text("collection", input.collection.as_deref(), 80)
}

#[cfg(feature = "server")]
async fn find(db: &impl Read, id: Uuid) -> rpc::Result<ClipRow> {
	ClipRow::find(db, Id::from_uuid(id))
		.await?
		.ok_or_else(|| super::not_found("clip"))
}

#[cfg(feature = "server")]
async fn with_case(db: &impl Read, row: ClipRow) -> rpc::Result<Clip> {
	let slug = match row.case_id {
		Some(id) => {
			Case::query()
				.filter(|case| case.id.eq(id))
				.shape::<CaseLink>()
				.first(db)
				.await?
				.map(|case| case.slug)
		}
		None => None,
	};

	Ok(to_clip(row, slug))
}

#[cfg(feature = "server")]
fn to_clip(row: ClipRow, case_slug: Option<String>) -> Clip {
	Clip {
		id: row.id.uuid(),
		content: ClipInput {
			url: row.url,
			title: row.title,
			site: row.site,
			author: row.author,
			published_at: row.published_at,
			quote: row.quote,
			note: row.note,
			origin: row.origin.0,
			collection: row.collection,
		},
		case_slug,
		created_at: row.created_at,
	}
}

#[cfg(feature = "server")]
fn apply_change(
	field: &str,
	current: Option<String>,
	change: Option<TextChange>,
	max: usize,
) -> rpc::Result<Option<String>> {
	match change {
		Some(TextChange::Set { value }) => {
			validation::text(field, &value, max).map_err(super::invalid)?;
			Ok(Some(value))
		}
		Some(TextChange::Clear) => Ok(None),
		None => Ok(current),
	}
}
