use std::collections::BTreeMap;

use leptoskit::query::QueryHandle;
use leptoskit::rpc::FnError;
use plumb_engine::Verdict;
use plumb_shared::case::CaseDocument;
use plumb_shared::case::ClaimCheck;
use plumb_shared::case::bundled_cases;
use plumb_shared::records::CaseDetail;
use plumb_shared::records::CaseSummary;
use plumb_shared::records::VerdictCounts;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Load<T> {
	Loading,
	Ready(T),
	Offline(T),
	Error,
	Missing,
}

pub(super) fn load<T: Clone + Send + Sync + 'static>(
	query: QueryHandle<T, FnError>,
	offline: impl FnOnce() -> Option<T>,
) -> Load<T> {
	if let Some(value) = query.data() {
		return Load::Ready(value);
	}
	match query.error() {
		None => Load::Loading,
		Some(error) if error.retryable() => offline().map_or(Load::Error, Load::Offline),
		Some(error) if error.code() == Some("not_found") => Load::Missing,
		Some(_) => Load::Error,
	}
}

pub(super) fn local_cases() -> Vec<CaseDocument> {
	bundled_cases().unwrap_or_default()
}

pub(super) fn local_detail(document: CaseDocument) -> Option<CaseDetail> {
	let mut findings = BTreeMap::new();
	for claim in &document.claims {
		if let ClaimCheck::Physics(check) = &claim.check {
			findings.insert(claim.id.clone(), check.finding().ok()?);
		}
	}
	Some(CaseDetail {
		document,
		public: true,
		findings,
	})
}

pub(super) fn local_summary(detail: CaseDetail) -> CaseSummary {
	let mut verdicts = VerdictCounts::default();
	for claim in &detail.document.claims {
		verdicts.add(
			detail
				.findings
				.get(&claim.id)
				.map_or(Verdict::CantTell, |finding| finding.verdict),
		);
	}
	let CaseDocument {
		slug,
		title,
		summary,
		place,
		time,
		illustrative,
		..
	} = detail.document;
	CaseSummary {
		slug,
		title,
		summary,
		place,
		time,
		illustrative,
		public: true,
		verdicts,
	}
}

pub(super) fn retry<T, E>(query: QueryHandle<T, E>) -> impl Fn() + Send + Sync + 'static
where
	T: Clone + Send + Sync + 'static,
	E: Clone + Send + Sync + 'static,
{
	move || query.invalidate()
}

#[cfg(test)]
pub(super) fn fixture() -> CaseDetail {
	local_detail(
		CaseDocument::from_json(include_str!(
			"../../../plumb_shared/tests/fixtures/harbour-sound.json"
		))
		.unwrap(),
	)
	.unwrap()
}
