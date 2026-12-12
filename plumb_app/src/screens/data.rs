use std::collections::BTreeMap;

use leptoskit::prelude::*;
use leptoskit::query::QueryHandle;
use leptoskit::rpc::FnError;
use leptoskit::rpc::Operation;
use leptoskit::rpc::client::use_rpc_query;
use plumb_engine::Verdict;
use plumb_shared::case::CaseDocument;
use plumb_shared::case::ClaimCheck;
#[cfg(not(all(target_arch = "wasm32", feature = "native")))]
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

#[track_caller]
pub(super) fn rpc_query<Q: Operation>(
	key: &impl std::hash::Hash,
	args: impl Fn() -> Q + Send + Sync + 'static,
) -> QueryHandle<Q::Output, FnError>
where
	Q::Output: Clone,
{
	// Both web and native rebuild the screen for each dial change. Keep one
	// observer until the screen leaves the tree, including across SSR passes.
	remember_keyed(key, || {
		use leptoskit::reactive::Owner;

		let owner = if cfg!(target_arch = "wasm32") {
			// A long-lived client must not retain each previous screen as a child.
			let client = leptoskit::query::use_query_client();
			let owner = Owner::new_root(Owner::current_shared_context());
			owner.with(|| client.provide());
			owner
		} else {
			// In-process SSR calls inherit the request, including its session.
			Owner::new()
		};
		let query = owner.with(|| use_rpc_query(args));
		ScreenQuery { owner, query }
	})
	.with_untracked(|screen| screen.query)
}

struct ScreenQuery<T> {
	owner: leptoskit::reactive::Owner,
	query: QueryHandle<T, FnError>,
}

impl<T> Drop for ScreenQuery<T> {
	fn drop(&mut self) {
		self.owner.cleanup();
	}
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

#[cfg(not(all(target_arch = "wasm32", feature = "native")))]
fn local_cases() -> Vec<CaseDocument> {
	bundled_cases().unwrap_or_default()
}

#[cfg(all(target_arch = "wasm32", feature = "native"))]
fn local_cases() -> Vec<CaseDocument> {
	// These compile-time fixtures are validated by the shared crate's tests.
	// Its full validator evaluates every physics claim, which belongs on the
	// host. Decode the trusted files here and let each plugin call check its inputs.
	plumb_shared::case::BUNDLED_CASES
		.iter()
		.map(|json| serde_json::from_str(json))
		.collect::<Result<Vec<_>, _>>()
		.unwrap_or_default()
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

pub(super) fn local_summary(detail: CaseDetail) -> CaseSummary {
	let mut verdicts = VerdictCounts::default();
	for claim in &detail.document.claims {
		match &claim.check {
			ClaimCheck::Evidence(_) => verdicts.add(Verdict::CantTell),
			ClaimCheck::Physics(_) => {
				if let Some(finding) = detail.findings.get(&claim.id) {
					verdicts.add(finding.verdict);
				}
			}
		}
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

pub(super) fn uncomputed(detail: &CaseDetail) -> usize {
	detail
		.document
		.claims
		.iter()
		.filter(|claim| {
			matches!(claim.check, ClaimCheck::Physics(_))
				&& !detail.findings.contains_key(&claim.id)
		})
		.count()
}

pub(super) fn offline_case(slug: &str, first_claim: Option<&str>) -> Load<CaseDetail> {
	let find = || local_cases().into_iter().find(|case| case.slug == slug);

	#[cfg(all(target_arch = "wasm32", feature = "native"))]
	return bundled_details(
		&("case", slug, first_claim),
		|| find().into_iter().collect(),
		first_claim,
	)
	.pop()
	.map_or(Load::Error, Load::Offline);
	#[cfg(not(all(target_arch = "wasm32", feature = "native")))]
	{
		let _ = first_claim;
		remember_keyed(&slug, || {
			find()
				.and_then(local_detail)
				.map_or(Load::Error, Load::Offline)
		})
		.get()
	}
}

pub(super) fn offline_catalogue() -> (Load<Page<CaseSummary>>, BTreeMap<String, usize>) {
	#[cfg(all(target_arch = "wasm32", feature = "native"))]
	{
		let details = bundled_details(&"catalogue", local_cases, None);
		let counts = details
			.iter()
			.filter_map(|detail| {
				let count = uncomputed(detail);
				(count > 0).then(|| (detail.document.slug.clone(), count))
			})
			.collect();
		let page = Page {
			items: details.into_iter().map(local_summary).collect(),
			next_offset: None,
		};
		(Load::Offline(page), counts)
	}
	#[cfg(not(all(target_arch = "wasm32", feature = "native")))]
	{
		let page = remember(|| {
			Load::Offline(Page {
				items: local_cases()
					.into_iter()
					.filter_map(local_detail)
					.map(local_summary)
					.collect(),
				next_offset: None,
			})
		})
		.get();
		(page, BTreeMap::new())
	}
}

#[cfg(all(target_arch = "wasm32", feature = "native"))]
fn bundled_details(
	key: &impl std::hash::Hash,
	documents: impl FnOnce() -> Vec<CaseDocument>,
	first_claim: Option<&str>,
) -> Vec<CaseDetail> {
	let slot = remember_keyed(key, || {
		let details = documents()
			.into_iter()
			.map(|document| {
				CaseDetail {
					document,
					public: true,
					findings: BTreeMap::new(),
				}
			})
			.collect::<Vec<_>>();
		(details, None::<super::compute::Task>)
	});
	if slot.with_untracked(|(_, task)| task.is_none()) {
		let mut jobs = slot.with_untracked(|(details, _)| {
			details
				.iter()
				.enumerate()
				.flat_map(|(index, detail)| {
					detail.document.claims.iter().filter_map(move |claim| {
						if let ClaimCheck::Physics(check) = &claim.check {
							Some((
								index,
								claim.id.clone(),
								check.instrument,
								check.inputs.clone(),
							))
						} else {
							None
						}
					})
				})
				.collect::<Vec<_>>()
		});
		if let Some(first) = first_claim {
			jobs.sort_by_key(|(_, id, ..)| id != first);
		}
		let task = super::compute::background(async move {
			for (index, id, instrument, inputs) in jobs {
				// A failed evaluation leaves that claim uncomputed. Other claims
				// still get their own verdicts, and the case remains readable.
				if let Ok(finding) = super::compute::evaluate_native(instrument, &inputs).await {
					slot.try_update(|(details, _)| details[index].findings.insert(id, finding));
				}
			}
		});
		slot.update(|(_, current)| *current = Some(task));
	}
	slot.with(|(details, _)| details.clone())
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
