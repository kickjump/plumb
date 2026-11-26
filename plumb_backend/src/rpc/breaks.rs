//! Counterexamples and rescues saved against a case's instrument.

#[cfg(feature = "server")]
use leptoskit::auth::SignedIn;
#[cfg(feature = "server")]
use leptoskit::db::Id;
#[cfg(feature = "server")]
use leptoskit::db::Json;
#[cfg(feature = "server")]
use leptoskit::db::Query;
#[cfg(feature = "server")]
use leptoskit::db::Read;
#[cfg(feature = "server")]
use leptoskit::server::tokio;
use leptoskit_rpc as rpc;
#[cfg(feature = "server")]
use plumb_db::Case;
#[cfg(feature = "server")]
use plumb_db::NewSavedBreak;
#[cfg(feature = "server")]
use plumb_db::SavedBreak as BreakRow;
#[cfg(feature = "server")]
use plumb_engine::EngineError;
#[cfg(feature = "server")]
use plumb_engine::Finding;
#[cfg(feature = "server")]
use plumb_engine::Inputs;
#[cfg(feature = "server")]
use plumb_engine::Verdict;
#[cfg(feature = "server")]
use plumb_engine::evaluate;
#[cfg(feature = "server")]
use plumb_shared::case::CaseDocument;
#[cfg(feature = "server")]
use plumb_shared::case::ClaimCheck;
#[cfg(feature = "server")]
use plumb_shared::case::PhysicsCheck;
use plumb_shared::records::BreakInput;
use plumb_shared::records::Page;
use plumb_shared::records::PageRequest;
use plumb_shared::records::SavedBreak;
#[cfg(feature = "server")]
use plumb_shared::validation;

/// Saves inputs that the server verifies break or rescue a check.
#[rpc::api(tag = "breaks")]
#[rpc::mutation]
pub async fn save_break(cx: &rpc::MutationCx, input: BreakInput) -> rpc::Result<SavedBreak> {
	let me = cx.get::<SignedIn>().ok_or_else(super::sign_in_required)?;
	validation::optional_text("note", input.note.as_deref(), 2000).map_err(super::invalid)?;
	let (case_id, _, document) = super::cases::find(cx.tx(), &input.case_slug).await?;
	let check = physics(&document, &input.claim_id)?;
	let (finding, within_plausible) = {
		let check = check.clone();
		tokio::task::spawn_blocking(move || verify_break(&check, &input.inputs))
			.await
			.map_err(|_| rpc::Error::server("could not verify the break"))??
	};

	let row = NewSavedBreak {
		owner_id: me.account,
		case_id,
		claim_id: input.claim_id,
		inputs: Json(finding.inputs),
		within_plausible,
		note: input.note,
	}
	.insert(cx.tx())
	.await?;

	Ok(to_break(row, document.slug))
}

/// Counts saved results for a physics claim the caller can read.
#[rpc::api(tag = "breaks")]
#[rpc::query]
pub async fn count_breaks(
	cx: &rpc::QueryCx,
	case_slug: String,
	claim_id: String,
) -> rpc::Result<u64> {
	let query = query(cx.db(), &case_slug, &claim_id).await?;
	Ok(query.count(cx.db()).await?)
}

/// Lists saved results for a physics claim the caller can read, newest first.
#[rpc::api(tag = "breaks")]
#[rpc::query]
pub async fn list_breaks(
	cx: &rpc::QueryCx,
	case_slug: String,
	claim_id: String,
	#[serde(default)] page: PageRequest,
) -> rpc::Result<Page<SavedBreak>> {
	let (offset, limit) = page.window().map_err(super::invalid)?;
	let query = query(cx.db(), &case_slug, &claim_id).await?;
	let rows = query
		.order_by(|row| row.created_at.desc())
		.order_by(|row| row.id.desc())
		.offset(offset)
		.limit(limit)
		.all(cx.db())
		.await?;
	let page = super::page(page, rows);
	let items = page
		.items
		.into_iter()
		.map(|row| to_break(row, case_slug.clone()))
		.collect();
	Ok(Page {
		items,
		next_offset: page.next_offset,
	})
}

#[cfg(feature = "server")]
fn verify_break(check: &PhysicsCheck, submitted: &Inputs) -> rpc::Result<(Finding, bool)> {
	let inputs = check.inputs.clone().merged(submitted);
	// The engine validates and resolves every input before running the model.
	let finding = evaluate(check.instrument, &inputs).map_err(invalid_inputs)?;
	let baseline = super::cases::compute(check)?;

	if !matches!(
		(baseline.verdict, finding.verdict),
		(Verdict::Holds | Verdict::Strained, Verdict::Breaks) | (Verdict::Breaks, Verdict::Holds)
	) {
		return Err(rpc::Error::invalid(
			"inputs: expected a break or a result that makes a broken claim hold",
		));
	}

	let within_plausible = finding.inputs.0.iter().all(|(key, value)| {
		match check.assumptions.get(key) {
			Some(assumption) => {
				(assumption.plausible.low..=assumption.plausible.high).contains(value)
			}
			// An omitted optional bound contributes no evidence. Only its unchanged
			// unknown value belongs to the case's baseline assumptions.
			None => {
				baseline
					.inputs
					.get(key)
					.is_some_and(|unknown| (unknown..=unknown).contains(value))
			}
		}
	});
	Ok((finding, within_plausible))
}

#[cfg(feature = "server")]
fn invalid_inputs(error: EngineError) -> rpc::Error {
	let field = match &error {
		EngineError::UnknownInput { key, .. }
		| EngineError::NotFinite { key }
		| EngineError::OutOfRange { key, .. } => format!("inputs.{key}"),
		_ => "inputs".to_owned(),
	};

	rpc::Error::invalid(format!("{field}: {error}"))
}

#[cfg(feature = "server")]
async fn query(db: &impl Read, slug: &str, claim_id: &str) -> rpc::Result<Query<BreakRow>> {
	let (case_id, _, document) = super::cases::find(db, slug).await?;
	physics(&document, claim_id)?;
	Ok(breaks_for(case_id, claim_id))
}

#[cfg(feature = "server")]
fn breaks_for(case: Id<Case>, claim_id: &str) -> Query<BreakRow> {
	BreakRow::query().filter(|row| row.case_id.eq(case) & row.claim_id.eq(claim_id))
}

#[cfg(feature = "server")]
fn physics<'a>(document: &'a CaseDocument, claim_id: &str) -> rpc::Result<&'a PhysicsCheck> {
	validation::slug("claim_id", claim_id).map_err(super::invalid)?;
	let claim = document
		.claims
		.iter()
		.find(|claim| claim.id == claim_id)
		.ok_or_else(|| super::not_found("claim"))?;

	match &claim.check {
		ClaimCheck::Physics(check) => Ok(check),
		ClaimCheck::Evidence(_) => {
			Err(rpc::Error::invalid(
				"claim_id: this claim has no physics check",
			))
		}
	}
}

#[cfg(feature = "server")]
fn to_break(row: BreakRow, case_slug: String) -> SavedBreak {
	SavedBreak {
		id: row.id.uuid(),
		case_slug,
		claim_id: row.claim_id,
		inputs: row.inputs.0,
		within_plausible: row.within_plausible,
		note: row.note,
		created_at: row.created_at,
	}
}
