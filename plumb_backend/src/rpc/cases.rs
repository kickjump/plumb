//! Reads case documents and computes their findings with the current engine.

#[cfg(feature = "server")]
use leptoskit::auth::SignedIn;
#[cfg(feature = "server")]
use leptoskit::db::DbError;
#[cfg(feature = "server")]
use leptoskit::db::Read;
use leptoskit_rpc as rpc;
#[cfg(feature = "server")]
use plumb_db::Case;
#[cfg(feature = "server")]
use plumb_db::ReleaseError;
#[cfg(feature = "server")]
use plumb_engine::Finding;
#[cfg(feature = "server")]
use plumb_engine::Verdict;
#[cfg(feature = "server")]
use plumb_shared::case::ClaimCheck;
use plumb_shared::records::CaseDetail;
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
	let (offset, limit) = page.window().map_err(super::invalid)?;
	let rows = Case::query()
		.filter(|case| case.public.eq(true))
		.order_by(|case| case.created_at.desc())
		.order_by(|case| case.id.desc())
		.limit(limit)
		.offset(offset)
		.all(cx.db())
		.await
		.map_err(case_read_error)?;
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
		.all(cx.db())
		.await
		.map_err(case_read_error)?;
	summarize(page, rows)
}

/// Opens a public or caller-owned case with a finding for each physics claim.
#[rpc::api(tag = "cases")]
#[rpc::query]
pub async fn get_case(cx: &rpc::QueryCx, slug: String) -> rpc::Result<CaseDetail> {
	let case = find(cx.db(), &slug).await?;
	let document = case.document.0;
	let mut findings = std::collections::BTreeMap::new();

	for claim in &document.claims {
		if let ClaimCheck::Physics(check) = &claim.check {
			findings.insert(claim.id.clone(), compute(check)?);
		}
	}

	Ok(CaseDetail {
		document,
		public: case.public,
		findings,
	})
}

/// Releases the exact case revision a signed-in owner reviewed.
#[rpc::api(internal, tag = "cases")]
#[rpc::mutation]
pub async fn release_case(cx: &rpc::MutationCx, slug: String, revision: String) -> rpc::Result<()> {
	let owner = cx.get::<SignedIn>().ok_or_else(super::sign_in_required)?;
	validation::slug("slug", &slug).map_err(super::invalid)?;
	let mut case = Case::query()
		.filter(|case| case.slug.eq(slug.as_str()) & case.owner_id.eq(Some(owner.account)))
		.first(cx.tx())
		.await
		.map_err(case_read_error)?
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

#[cfg(feature = "server")]
pub(super) async fn find(db: &impl Read, slug: &str) -> rpc::Result<Case> {
	validation::slug("slug", slug).map_err(super::invalid)?;
	Case::query()
		.filter(|case| case.slug.eq(slug))
		.first(db)
		.await
		.map_err(case_read_error)?
		.ok_or_else(|| super::not_found("case"))
}

#[cfg(feature = "server")]
pub(super) fn case_read_error(error: DbError) -> rpc::Error {
	if let DbError::Decode(detail) = &error
		&& detail.to_string().contains("version: case format version")
	{
		return rpc::Error::Refused {
			code: "case_needs_newer_reader".to_owned(),
			message: "this case format needs a newer reader".to_owned(),
			status: 409,
		};
	}
	error.into()
}

#[cfg(feature = "server")]
fn summarize(request: PageRequest, rows: Vec<Case>) -> rpc::Result<Page<CaseSummary>> {
	let page = super::page(request, rows);
	let items = page
		.items
		.into_iter()
		.map(summary)
		.collect::<rpc::Result<_>>()?;
	Ok(Page {
		items,
		next_offset: page.next_offset,
	})
}

#[cfg(feature = "server")]
fn summary(case: Case) -> rpc::Result<CaseSummary> {
	let document = case.document.0;
	let mut verdicts = VerdictCounts::default();

	for claim in &document.claims {
		verdicts.add(match &claim.check {
			ClaimCheck::Physics(check) => compute(check)?.verdict,
			ClaimCheck::Evidence(_) => Verdict::CantTell,
		});
	}

	Ok(CaseSummary {
		slug: case.slug,
		title: case.title,
		summary: case.summary,
		place: document.place,
		time: document.time,
		illustrative: document.illustrative,
		public: case.public,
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
