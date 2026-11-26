//! Reads case documents and computes their findings with the current engine.

#[cfg(feature = "server")]
use leptoskit::auth::SignedIn;
#[cfg(feature = "server")]
use leptoskit::db::Id;
#[cfg(feature = "server")]
use leptoskit::db::Read;
use leptoskit_rpc as rpc;
#[cfg(feature = "server")]
use plumb_db::Case;
#[cfg(feature = "server")]
use plumb_db::ReadCase;
#[cfg(feature = "server")]
use plumb_db::ReleaseError;
#[cfg(feature = "server")]
use plumb_engine::Finding;
#[cfg(feature = "server")]
use plumb_engine::Verdict;
#[cfg(feature = "server")]
use plumb_shared::case::CaseDecodeError;
#[cfg(feature = "server")]
use plumb_shared::case::CaseDocument;
#[cfg(feature = "server")]
use plumb_shared::case::ClaimCheck;
use plumb_shared::records::CaseDetail;
use plumb_shared::records::CasePage;
use plumb_shared::records::CaseSummary;
use plumb_shared::records::Page;
use plumb_shared::records::PageRequest;
#[cfg(feature = "server")]
use plumb_shared::records::VerdictCounts;
#[cfg(feature = "server")]
use plumb_shared::validation;

/// Lists public cases, most recently added first.
#[rpc::api(tag = "cases")]
#[rpc::query]
pub async fn list_public_cases(
	cx: &rpc::QueryCx,
	#[serde(default)] page: PageRequest,
) -> rpc::Result<Page<CaseSummary>> {
	Ok(public_case_page(cx.db(), page).await?.page)
}

/// Lists public cases and counts rows skipped because they need a newer reader.
#[rpc::api(tag = "cases")]
#[rpc::query]
pub async fn list_public_cases_with_count(
	cx: &rpc::QueryCx,
	#[serde(default)] page: PageRequest,
) -> rpc::Result<CasePage> {
	public_case_page(cx.db(), page).await
}

#[cfg(feature = "server")]
async fn public_case_page(db: &impl Read, page: PageRequest) -> rpc::Result<CasePage> {
	let (offset, limit) = page.window().map_err(super::invalid)?;
	let rows = Case::query()
		.filter(|case| case.public.eq(true))
		.order_by(|case| case.created_at.desc())
		.order_by(|case| case.id.desc())
		.limit(limit)
		.offset(offset)
		.shape::<ReadCase>()
		.all(db)
		.await?;
	summarize(page, rows)
}

/// Lists the signed-in person's cases, most recently added first.
#[rpc::api(tag = "cases")]
#[rpc::query]
pub async fn list_my_cases(
	cx: &rpc::QueryCx,
	#[serde(default)] page: PageRequest,
) -> rpc::Result<Page<CaseSummary>> {
	let me = cx.get::<SignedIn>().ok_or_else(super::sign_in_required)?;
	let (offset, limit) = page.window().map_err(super::invalid)?;
	let rows = Case::query()
		.filter(|case| case.owner_id.eq(Some(me.account)))
		.order_by(|case| case.created_at.desc())
		.order_by(|case| case.id.desc())
		.limit(limit)
		.offset(offset)
		.shape::<ReadCase>()
		.all(cx.db())
		.await?;
	Ok(summarize(page, rows)?.page)
}

/// Opens a public or caller-owned case with a finding for each physics claim.
#[rpc::api(tag = "cases")]
#[rpc::query]
pub async fn get_case(cx: &rpc::QueryCx, slug: String) -> rpc::Result<CaseDetail> {
	let (_, public, document) = find(cx.db(), &slug).await?;
	let mut findings = std::collections::BTreeMap::new();

	for claim in &document.claims {
		if let ClaimCheck::Physics(check) = &claim.check {
			findings.insert(claim.id.clone(), compute(check)?);
		}
	}

	Ok(CaseDetail {
		document,
		public,
		findings,
	})
}

/// Releases the exact case revision a signed-in owner reviewed.
#[rpc::api(internal, tag = "cases")]
#[rpc::mutation]
pub async fn release_case(cx: &rpc::MutationCx, slug: String, revision: String) -> rpc::Result<()> {
	let owner = cx.get::<SignedIn>().ok_or_else(super::sign_in_required)?;
	validation::slug("slug", &slug).map_err(super::invalid)?;
	let row = Case::query()
		.filter(|case| case.slug.eq(slug.as_str()) & case.owner_id.eq(Some(owner.account)))
		.shape::<ReadCase>()
		.first(cx.tx())
		.await?
		.ok_or_else(|| super::not_found("case"))?;
	row.document.map_err(case_read_error)?;
	let mut case = Case::find(cx.tx(), row.id)
		.await?
		.ok_or_else(|| super::not_found("case"))?;
	case.release_revision(cx.tx(), &revision)
		.await
		.map_err(|error| {
			match error {
				ReleaseError::Invalid(error) => super::invalid(error),
				ReleaseError::Stale => rpc::Error::conflict(error.to_string()),
				ReleaseError::Database(error) => rpc::Error::from(error),
				ReleaseError::OwnerRequired | ReleaseError::OwnedSlug(_) => {
					super::not_found("case")
				}
			}
		})
}

/// Makes the signed-in owner's case private and retains its release history.
#[rpc::api(internal, tag = "cases")]
#[rpc::mutation]
pub async fn withdraw_case(cx: &rpc::MutationCx, slug: String) -> rpc::Result<()> {
	let owner = cx.get::<SignedIn>().ok_or_else(super::sign_in_required)?;
	validation::slug("slug", &slug).map_err(super::invalid)?;
	if !plumb_db::withdraw_owned_case(cx.tx(), owner.account, &slug).await? {
		return Err(super::not_found("case"));
	}
	Ok(())
}

#[cfg(feature = "server")]
pub(crate) async fn find(
	db: &impl Read,
	slug: &str,
) -> rpc::Result<(Id<Case>, bool, CaseDocument)> {
	validation::slug("slug", slug).map_err(super::invalid)?;
	let row = Case::query()
		.filter(|case| case.slug.eq(slug))
		.shape::<ReadCase>()
		.first(db)
		.await?
		.ok_or_else(|| super::not_found("case"))?;
	Ok((row.id, row.public, row.document.map_err(case_read_error)?))
}

#[cfg(feature = "server")]
pub(crate) fn case_read_error(error: CaseDecodeError) -> rpc::Error {
	match error {
		CaseDecodeError::NewerVersion(_) => {
			rpc::Error::Refused {
				code: "case_needs_newer_reader".to_owned(),
				message: error.to_string(),
				status: 409,
			}
		}
		CaseDecodeError::Invalid(error) => {
			eprintln!("stored case decode failed: {error}");
			rpc::Error::server("could not read a stored case")
		}
	}
}

#[cfg(feature = "server")]
fn summarize(request: PageRequest, rows: Vec<ReadCase>) -> rpc::Result<CasePage> {
	let page = super::page(request, rows);
	let mut items = Vec::with_capacity(page.items.len());
	let mut skipped_newer = 0;
	for row in page.items {
		match row.document {
			Ok(document) => items.push(summary(document, row.public)?),
			Err(CaseDecodeError::NewerVersion(_)) => skipped_newer += 1,
			Err(error) => return Err(case_read_error(error)),
		}
	}
	Ok(CasePage {
		page: Page {
			items,
			next_offset: page.next_offset,
		},
		skipped_newer,
	})
}

#[cfg(feature = "server")]
fn summary(document: CaseDocument, public: bool) -> rpc::Result<CaseSummary> {
	let mut verdicts = VerdictCounts::default();

	for claim in &document.claims {
		verdicts.add(match &claim.check {
			ClaimCheck::Physics(check) => compute(check)?.verdict,
			ClaimCheck::Evidence(_) => Verdict::CantTell,
		});
	}

	Ok(CaseSummary {
		slug: document.slug,
		title: document.title,
		summary: document.summary,
		place: document.place,
		time: document.time,
		illustrative: document.illustrative,
		public,
		verdicts,
	})
}

#[cfg(feature = "server")]
pub(super) fn compute(check: &plumb_shared::case::PhysicsCheck) -> rpc::Result<Finding> {
	check.finding().map_err(|error| {
		eprintln!(
			"stored physics check rejected by {}: {error}",
			check.instrument
		);
		rpc::Error::server("could not run a stored physics check")
	})
}
