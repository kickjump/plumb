//! Cases and the records people add to them.

mod narration;
#[cfg(feature = "server")]
mod read_case;
mod release;

use leptoskit_auth::Account;
#[cfg(feature = "server")]
use leptoskit_auth::AuthContext;
use leptoskit_db::Id;
use leptoskit_db::Json;
use leptoskit_db::Timestamp;
use leptoskit_db::geo::Geography;
use leptoskit_db::geo::Point;
use leptoskit_db::policy;
use leptoskit_db::table;
pub use narration::*;
use plumb_shared::case::CaseDocument;
use plumb_shared::records::AnswerContent;
use plumb_shared::records::ClipOrigin;
#[cfg(feature = "server")]
pub use read_case::*;
pub use release::*;

/// A case with indexed metadata and its versioned document.
#[table(
	name = "cases",
	index(owner_id),
	index(public, created_at),
	index(title),
	index(event_start),
	hooks(before_write, after_update)
)]
#[policy(select, |case, cx| case.public.eq(true)
	| cx.signed_in(|me| case.owner_id.eq(Some(me.account))))]
#[policy(update, |case, cx| cx.signed_in(|me| case.owner_id.eq(Some(me.account))))]
pub struct Case {
	pub id: Id<Case>,
	/// The owning account, or no account for a bundled case.
	#[db(on_delete = cascade)]
	pub owner_id: Option<Id<Account>>,
	/// Whether the case is visible to the public.
	pub public: bool,
	/// The document's URL slug.
	#[db(unique, min_len = 1, max_len = 80)]
	pub slug: String,
	/// The document's display title.
	#[db(min_len = 1, max_len = 160)]
	pub title: String,
	/// The document's one-line summary.
	#[db(min_len = 1, max_len = 320)]
	pub summary: String,
	/// The main place named by the document.
	#[db(geo(index))]
	pub location: Geography<Point>,
	/// Start of the document's main event.
	pub event_start: Option<Timestamp>,
	/// The case's complete editorial content.
	pub document: Json<CaseDocument>,
	/// Receipt written by the owner-release operation or the bundled import.
	release: Option<Json<CaseRelease>>,
	#[db(created_at)]
	pub created_at: Timestamp,
	#[db(updated_at)]
	pub updated_at: Timestamp,
}

#[cfg(feature = "server")]
impl NewCase {
	/// Prepares an unreleased row from a case document.
	pub fn from_document(document: CaseDocument, owner_id: Option<Id<Account>>) -> Self {
		Self {
			owner_id,
			public: false,
			release: None,
			slug: document.slug.clone(),
			title: document.title.clone(),
			summary: document.summary.clone(),
			location: geography(document.place.point),
			event_start: document.time.map(|time| time.start),
			document: Json(document),
		}
	}
}

#[cfg(feature = "server")]
impl leptoskit_db::BeforeWrite for Case {
	fn before_write(
		&mut self,
		cx: &leptoskit_db::WriteContext<'_, Self>,
	) -> leptoskit_db::Result<()> {
		self.document.0.validate().map_err(case_field_error)?;
		self.document
			.0
			.validate_explainer_rendering()
			.map_err(case_field_error)?;
		self.check_release(cx)?;
		let document = &self.document.0;
		self.slug.clone_from(&document.slug);
		self.title.clone_from(&document.title);
		self.summary.clone_from(&document.summary);
		self.location = geography(document.place.point);
		self.event_start = document.time.map(|time| time.start);
		Ok(())
	}
}

#[cfg(feature = "server")]
impl leptoskit_db::AfterUpdate for Case {
	async fn after_update(
		old: &Self,
		new: &Self,
		tx: &impl leptoskit_db::Connection,
	) -> leptoskit_db::Result<()> {
		if old.document.0 != new.document.0 {
			narration::prune_case_links(tx, new).await?;
		}
		Ok(())
	}
}

/// A private investigation. Only the inputs are stored so reports reflect the current model.
#[table(name = "investigations", index(owner_id, updated_at))]
#[policy(all, |row, cx| cx.signed_in(|me| row.owner_id.eq(me.account)))]
pub struct Investigation {
	pub id: Id<Investigation>,
	/// The only account allowed to read or change this document.
	#[db(on_delete = cascade)]
	pub owner_id: Id<Account>,
	/// The author's observation, scenarios and evidence.
	pub document: Json<plumb_shared::investigation::Investigation>,
	#[db(updated_at)]
	pub updated_at: Timestamp,
}

/// A link and optional excerpt kept by one account.
#[table(
	name = "clips",
	index(owner_id, created_at),
	index(owner_id, collection, created_at)
)]
#[policy(all, |clip, cx| cx.signed_in(|me| clip.owner_id.eq(me.account)))]
pub struct Clip {
	pub id: Id<Clip>,
	/// Account that can read or change this clip.
	#[db(on_delete = cascade)]
	pub owner_id: Id<Account>,
	/// Clipped page's URL.
	#[db(min_len = 1, max_len = 2048)]
	pub url: String,
	/// Captured title.
	#[db(min_len = 1, max_len = 300)]
	pub title: String,
	/// Source site.
	#[db(max_len = 160)]
	pub site: Option<String>,
	/// Source author.
	#[db(max_len = 160)]
	pub author: Option<String>,
	/// Publication time.
	pub published_at: Option<Timestamp>,
	/// Selected excerpt.
	#[db(max_len = 5000)]
	pub quote: Option<String>,
	/// Owner's annotation.
	#[db(max_len = 2000)]
	pub note: Option<String>,
	/// How this clip entered the inbox.
	pub origin: Json<ClipOrigin>,
	/// Optional folder name.
	#[db(max_len = 80)]
	pub collection: Option<String>,
	/// The case created from this clip, if any.
	#[db(on_delete = set_null)]
	pub case_id: Option<Id<Case>>,
	#[db(created_at)]
	pub created_at: Timestamp,
}

/// A set of inputs that flipped a case's physics check.
#[table(
	name = "saved_breaks",
	index(case_id, claim_id, created_at),
	index(owner_id)
)]
#[policy(select, |saved, cx| cx.exists(Case::query().filter(|case| case.id.eq(saved.case_id))))]
#[policy(insert, |saved, cx| cx.signed_in(|me| saved.owner_id.eq(me.account))
	& cx.exists(Case::query().filter(|case| case.id.eq(saved.case_id))))]
pub struct SavedBreak {
	pub id: Id<SavedBreak>,
	/// The account that saved this result.
	#[db(on_delete = cascade)]
	pub owner_id: Id<Account>,
	/// Case containing the claim.
	#[db(on_delete = cascade)]
	pub case_id: Id<Case>,
	/// The claim's stable ID within the case document.
	#[db(min_len = 1, max_len = 80)]
	pub claim_id: String,
	/// The full input set for the saved model run.
	pub inputs: Json<plumb_engine::Inputs>,
	/// Whether the run stayed within the documented plausible ranges when saved.
	pub within_plausible: bool,
	/// The author's public note.
	#[db(max_len = 2000)]
	pub note: Option<String>,
	#[db(created_at)]
	pub created_at: Timestamp,
}

/// A public question about a place.
#[table(name = "questions", index(author_id))]
#[policy(select, |_question, _| leptoskit_db::Expr::always())]
#[policy(insert, |question, cx| cx.signed_in(|me| question.author_id.eq(me.account)))]
pub struct Question {
	pub id: Id<Question>,
	/// Account that asked the question.
	#[db(on_delete = cascade)]
	pub author_id: Id<Account>,
	/// The question someone asked.
	#[db(min_len = 1, max_len = 500)]
	pub text: String,
	/// The place being asked about.
	#[db(geo(index))]
	pub location: Geography<Point>,
	/// Display name of the place.
	#[db(min_len = 1, max_len = 120)]
	pub place_label: String,
	/// Related case, when present.
	#[db(on_delete = set_null)]
	pub case_id: Option<Id<Case>>,
	#[db(created_at)]
	pub created_at: Timestamp,
}

/// An answer to a question about a place.
#[table(name = "answers", index(question_id, created_at), index(author_id))]
#[policy(select, |_answer, _| leptoskit_db::Expr::always())]
#[policy(insert, |answer, cx| cx.signed_in(|me| answer.author_id.eq(me.account)))]
pub struct Answer {
	pub id: Id<Answer>,
	/// Account that provided the answer.
	#[db(on_delete = cascade)]
	pub author_id: Id<Account>,
	/// Question this answers.
	#[db(on_delete = cascade)]
	pub question_id: Id<Question>,
	/// Measurement or documentary evidence.
	pub content: Json<AnswerContent>,
	/// Whether the public may see the answering account's display name.
	#[db(default = false)]
	pub show_author: bool,
	#[db(created_at)]
	pub created_at: Timestamp,
}

/// Converts case coordinates to a SQLite geography with longitude first.
pub fn geography(point: plumb_shared::case::Point) -> Geography<Point> {
	Geography(Point::new(point.lon_deg, point.lat_deg))
}

/// Reads decimal degree coordinates from a database point.
pub fn point(location: &Geography<Point>) -> plumb_shared::case::Point {
	plumb_shared::case::Point {
		lat_deg: location.0.y(),
		lon_deg: location.0.x(),
	}
}
