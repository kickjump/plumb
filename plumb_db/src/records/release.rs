//! Release receipts belong to the case row and cover exactly one document.

use leptoskit_auth::Account;
#[cfg(feature = "server")]
use leptoskit_auth::SignedIn;
#[cfg(feature = "server")]
use leptoskit_db::Db;
#[cfg(feature = "server")]
use leptoskit_db::DbError;
use leptoskit_db::Id;
#[cfg(feature = "server")]
use leptoskit_db::Json;
use leptoskit_db::Timestamp;
#[cfg(feature = "server")]
use leptoskit_db::Tx;
#[cfg(feature = "server")]
use leptoskit_db::WriteContext;
#[cfg(feature = "server")]
use leptoskit_db::now;
#[cfg(feature = "server")]
use plumb_shared::case::bundled_cases;
#[cfg(feature = "server")]
use plumb_shared::validation::InvalidField;
use serde::Deserialize;
use serde::Serialize;

#[cfg(feature = "server")]
use super::Case;
#[cfg(feature = "server")]
use super::NewCase;

#[cfg(feature = "server")]
const BUNDLE_IMPORT: &str = "import cases compiled into this build";

/// How this case revision was released.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReleaseSource {
	/// The signed-in owner explicitly released the revision.
	Owner(Id<Account>),
	/// The revision was compiled into this build's public bundle.
	#[serde(alias = "merged_bundle")]
	BundledBuild,
}

/// A trusted record of the revision and the time of release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaseRelease {
	id: Id<CaseRelease>,
	/// Who or what authorised release.
	pub source: ReleaseSource,
	/// UTC time the store recorded the release.
	pub at: Timestamp,
	/// SHA-256 of the released canonical JSON.
	pub revision: String,
}

/// Why a case revision could not be released.
#[cfg(feature = "server")]
#[derive(Debug, thiserror::Error)]
pub enum ReleaseError {
	/// The document or receipt is invalid.
	#[error(transparent)]
	Invalid(#[from] InvalidField),
	/// The requested revision no longer matches the stored document.
	#[error("the case changed; review the current revision before releasing it")]
	Stale,
	/// The caller does not own this case.
	#[error("only the signed-in owner can release an owned case")]
	OwnerRequired,
	/// A bundled slug belongs to an account.
	#[error("slug: {0} belongs to an account")]
	OwnedSlug(String),
	/// The store refused or failed the write.
	#[error(transparent)]
	Database(#[from] DbError),
}

#[cfg(feature = "server")]
impl Case {
	/// The most recent release record, including when a later edit made the case private.
	pub fn last_release(&self) -> Option<&CaseRelease> {
		self.release.as_deref()
	}

	/// Releases a revision reviewed by the signed-in owner in the current transaction.
	///
	/// # Errors
	///
	/// Refuses a stale revision, an unauthorised caller, or an invalid document.
	pub async fn release_revision(&mut self, tx: &Tx, revision: &str) -> Result<(), ReleaseError> {
		let Some(owner) = self.owner_id else {
			return Err(ReleaseError::OwnerRequired);
		};
		let current = self.document.0.revision()?;
		if revision != current {
			return Err(ReleaseError::Stale);
		}
		self.release = Some(Json(CaseRelease {
			id: Id::new(),
			source: ReleaseSource::Owner(owner),
			at: now(),
			revision: current,
		}));
		self.public = true;
		self.save(tx).await?;
		Ok(())
	}

	pub(super) fn check_release(
		&mut self,
		cx: &WriteContext<'_, Self>,
	) -> leptoskit_db::Result<()> {
		let old = cx.old();
		let release = self.last_release();
		let old_release = old.and_then(Self::last_release);
		let revision = self.document.0.revision().map_err(case_field_error)?;

		if release == old_release {
			if self.public && !old.is_some_and(|row| row.public) {
				return Err(release_required());
			}
			self.public &= release.is_some_and(|release| release.revision == revision)
				&& old.is_some_and(|row| row.owner_id == self.owner_id);
			return Ok(());
		}

		let release = release.ok_or_else(release_required)?;
		let authorised = match release.source {
			ReleaseSource::Owner(owner) => {
				let signed_in_owner = self.owner_id == Some(owner)
					&& cx
						.context()
						.and_then(|context| context.get::<SignedIn>())
						.is_some_and(|caller| caller.account == owner);
				if signed_in_owner && let Some(row) = old.filter(|row| row.owner_id == Some(owner))
				{
					row.document.0.revision().map_err(case_field_error)? == revision
				} else {
					false
				}
			}
			ReleaseSource::BundledBuild => {
				cx.reason() == Some(BUNDLE_IMPORT)
					&& self.owner_id.is_none()
					&& old.is_none_or(|row| row.owner_id.is_none())
			}
		};
		if !authorised || !self.public || release.revision != revision {
			return Err(release_required());
		}
		Ok(())
	}
}

/// Withdraws an owned case, retaining the receipt as release history.
///
/// # Errors
///
/// Returns a database error if the private transition cannot be saved.
#[cfg(feature = "server")]
pub async fn withdraw_owned_case(
	tx: &Tx,
	owner: Id<Account>,
	slug: &str,
) -> leptoskit_db::Result<bool> {
	let withdrawn = Case::update()
		.filter(|row| row.owner_id.eq(Some(owner)) & row.slug.eq(slug))
		.set(|row| row.public, false)
		.set(|row| row.updated_at, now())
		// This only removes visibility and works even for an unreadable document.
		.allow_skipping_hooks()
		.run(tx)
		.await?;
	Ok(withdrawn > 0)
}

/// Imports exactly the public case bundle compiled into this build.
///
/// # Errors
///
/// Rolls back the batch on an invalid case, owned slug, or database failure.
#[cfg(feature = "server")]
pub async fn import_bundled_cases(db: &Db) -> Result<(), ReleaseError> {
	let documents = bundled_cases()?;
	db.system(BUNDLE_IMPORT)
		.transaction(async move |tx| {
			let slugs = documents
				.iter()
				.map(|document| document.slug.as_str())
				.collect::<Vec<_>>();
			Case::update()
				.filter(|row| {
					row.owner_id.is_null() & row.public.eq(true) & !row.slug.in_list(slugs)
				})
				.set(|row| row.public, false)
				.set(|row| row.updated_at, now())
				// An omitted revision may have been compiled into a newer build.
				.allow_skipping_hooks()
				.run(tx)
				.await?;

			for document in documents {
				let revision = document.revision()?;
				let current = Case::query()
					.filter(|row| row.slug.eq(document.slug.as_str()))
					.first(tx)
					.await?;
				if current.as_ref().is_some_and(|row| row.owner_id.is_some()) {
					return Err(ReleaseError::OwnedSlug(document.slug));
				}
				if current.as_ref().is_some_and(|row| {
					row.public
						&& row.last_release().is_some_and(|release| {
							release.source == ReleaseSource::BundledBuild
								&& release.revision == revision
						})
				}) {
					continue;
				}
				let receipt = Some(Json(CaseRelease {
					id: Id::new(),
					source: ReleaseSource::BundledBuild,
					at: now(),
					revision,
				}));
				match current {
					Some(mut row) => {
						row.release = receipt;
						row.public = true;
						row.document = Json(document);
						row.save(tx).await?;
					}
					None => {
						let mut row = NewCase::from_document(document, None);
						row.release = receipt;
						row.public = true;
						row.insert(tx).await?;
					}
				}
			}
			Ok(())
		})
		.await
}

#[cfg(feature = "server")]
fn release_required() -> DbError {
	case_field_error(InvalidField::new(
		"public",
		"release the current revision before making a case public",
	))
}

#[cfg(feature = "server")]
pub(super) fn case_field_error(error: InvalidField) -> DbError {
	leptoskit_db::ValidationErrors {
		errors: vec![leptoskit_db::validate::FieldError {
			field: error.field,
			rule: leptoskit_db::validate::Rule::Format(format!("valid ({})", error.message)),
		}],
	}
	.into()
}
