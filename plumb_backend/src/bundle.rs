//! Publishes the embedded case documents during server startup.

use leptoskit::db::Db;
use leptoskit::db::DbError;
use leptoskit::db::Json;
use plumb_db::Case;
use plumb_db::NewCase;
use plumb_shared::case::CaseDocument;
use plumb_shared::case::bundled_cases;
use plumb_shared::validation::InvalidField;

/// Why the public case bundle could not be imported.
#[derive(Debug, thiserror::Error)]
pub enum PublishError {
	/// One of the compiled-in documents is invalid.
	#[error(transparent)]
	Invalid(#[from] InvalidField),
	/// An account already owns this slug.
	#[error("slug: {0} belongs to an account")]
	OwnedSlug(String),
	/// An agent-drafted or unpublished draft cannot be published publicly.
	#[error("authorship.publication: {0} is a draft and cannot be published")]
	UnpublishedDraft(String),
	/// Reading or writing the bundle failed.
	#[error(transparent)]
	Database(#[from] DbError),
}

/// Publishes all cases compiled into the application.
///
/// # Errors
///
/// Returns an error if a bundled document is invalid or cannot be published.
pub async fn publish_bundled_cases(db: &Db) -> Result<(), PublishError> {
	let documents = bundled_cases()?;
	publish_cases(db, documents).await
}

/// Imports a complete batch of editorial cases in one transaction.
///
/// Identical rows keep their IDs and timestamps. A changed document replaces
/// the previous version at the same slug.
///
/// # Errors
///
/// Rolls back if a document is invalid, conflicts with an owned case,
/// or cannot be written.
pub async fn publish_cases(db: &Db, documents: Vec<CaseDocument>) -> Result<(), PublishError> {
	if documents.is_empty() {
		return Ok(());
	}

	db.system("publish bundled cases")
		.transaction(async move |tx| {
			for document in documents {
				if document.is_draft() {
					return Err(PublishError::UnpublishedDraft(document.slug));
				}

				let current = Case::query()
					.filter(|row| row.slug.eq(document.slug.as_str()))
					.first(tx)
					.await?;

				match current {
					Some(row) if row.owner_id.is_some() => {
						return Err(PublishError::OwnedSlug(document.slug));
					}
					Some(mut row) if !row.public || row.document.0 != document => {
						row.public = true;
						row.document = Json(document);
						row.save(tx).await?;
					}
					Some(_) => {}
					None => {
						NewCase::from_document(document, None, true)
							.insert(tx)
							.await?;
					}
				}
			}

			Ok(())
		})
		.await
}
