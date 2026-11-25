use std::collections::BTreeMap;

use leptoskit::prelude::*;
use leptoskit::query::QueryHandle;
use leptoskit::rpc::FnError;
use plumb_engine::Verdict;
use plumb_shared::case::CaseDocument;
use plumb_shared::case::ClaimCheck;
use plumb_shared::case::bundled_cases;
use plumb_shared::records::CaseDetail;
use plumb_shared::records::CaseSummary;
use plumb_shared::records::Page;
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
	offline: impl FnOnce() -> Load<T>,
) -> Load<T> {
	if let Some(value) = query.data() {
		return Load::Ready(value);
	}
	match query.error() {
		None => Load::Loading,
		Some(error) if error.retryable() => offline(),
		Some(error) if error.code() == Some("not_found") => Load::Missing,
		Some(_) => Load::Error,
	}
}

fn local_cases() -> Vec<CaseDocument> {
	bundled_cases().unwrap_or_default()
}

#[cfg(not(all(target_arch = "wasm32", feature = "native")))]
fn local_detail(document: CaseDocument) -> Option<CaseDetail> {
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

fn local_summary(detail: CaseDetail) -> CaseSummary {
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

pub(super) fn offline_case(slug: &str) -> Load<CaseDetail> {
	let find = |slug| local_cases().into_iter().find(|case| case.slug == slug);

	#[cfg(all(target_arch = "wasm32", feature = "native"))]
	return offline(&("case", slug), || {
		let slug = slug.to_owned();
		async move { local_detail_native(find(slug)?).await }
	});
	#[cfg(not(all(target_arch = "wasm32", feature = "native")))]
	remember_keyed(&slug, || {
		find(slug)
			.and_then(local_detail)
			.map_or(Load::Error, Load::Offline)
	})
	.get()
}

pub(super) fn offline_catalogue() -> Load<Page<CaseSummary>> {
	#[cfg(all(target_arch = "wasm32", feature = "native"))]
	return offline(&"catalogue", || {
		async {
			let mut items = Vec::new();
			for case in local_cases() {
				if let Some(detail) = local_detail_native(case).await {
					items.push(local_summary(detail));
				}
			}
			Some(Page {
				items,
				next_offset: None,
			})
		}
	});
	#[cfg(not(all(target_arch = "wasm32", feature = "native")))]
	remember(|| {
		Load::Offline(Page {
			items: local_cases()
				.into_iter()
				.filter_map(local_detail)
				.map(local_summary)
				.collect(),
			next_offset: None,
		})
	})
	.get()
}

#[cfg(all(target_arch = "wasm32", feature = "native"))]
fn offline<T: Clone + Send + Sync + 'static, F: Future<Output = Option<T>> + 'static>(
	key: &impl std::hash::Hash,
	prepare: impl FnOnce() -> F,
) -> Load<T> {
	let slot = remember_keyed(key, || (Load::Loading, None::<super::compute::Task>));
	if slot.with_untracked(|(_, task)| task.is_none()) {
		let request = prepare();
		let task = super::compute::background(async move {
			let result = request.await.map_or(Load::Error, Load::Offline);
			slot.try_update(|(state, _)| *state = result);
		});
		slot.update(|(_, current)| *current = Some(task));
	}
	slot.with(|(state, _)| state.clone())
}

#[cfg(all(target_arch = "wasm32", feature = "native"))]
async fn local_detail_native(document: CaseDocument) -> Option<CaseDetail> {
	let mut findings = BTreeMap::new();
	for claim in &document.claims {
		if let ClaimCheck::Physics(check) = &claim.check {
			let finding = super::compute::evaluate_native(check.instrument, &check.inputs)
				.await
				.ok()?;
			findings.insert(claim.id.clone(), finding);
		}
	}
	Some(CaseDetail {
		document,
		public: true,
		findings,
	})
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
