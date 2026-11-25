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
use leptoskit_rpc as rpc;
#[cfg(feature = "server")]
use plumb_db::Case;
#[cfg(feature = "server")]
use plumb_db::NewSavedBreak;
#[cfg(feature = "server")]
use plumb_db::SavedBreak as BreakRow;
#[cfg(feature = "server")]
use plumb_engine::Inputs;
#[cfg(feature = "server")]
use plumb_engine::describe;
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

/// Saves a signed-in reader's reported break or rescue.
#[rpc::api(tag = "breaks")]
#[rpc::mutation]
pub async fn save_break(cx: &rpc::MutationCx, input: BreakInput) -> rpc::Result<SavedBreak> {
	let me = cx.get::<SignedIn>().ok_or_else(super::sign_in_required)?;
	validation::optional_text("note", input.note.as_deref(), 2000).map_err(super::invalid)?;
	let case = super::cases::find(cx.tx(), &input.case_slug).await?;
	let check = physics(&case, &input.claim_id)?;
	let inputs = saved_inputs(check, &input.inputs)?;

	let within_plausible = inputs.0.iter().all(|(key, value)| {
		check.assumptions.get(key).is_some_and(|assumption| {
			(assumption.plausible.low..=assumption.plausible.high).contains(value)
		})
	});

	let row = NewSavedBreak {
		owner_id: me.account,
		case_id: case.id,
		claim_id: input.claim_id,
		inputs: Json(inputs),
		within_plausible,
		note: input.note,
	}
	.insert(cx.tx())
	.await?;

	Ok(to_break(row, case.slug))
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
fn saved_inputs(check: &PhysicsCheck, submitted: &Inputs) -> rpc::Result<Inputs> {
	let instrument = describe(check.instrument);
	let mut inputs = Inputs::default();

	for key in submitted.0.keys() {
		if !check.inputs.0.contains_key(key) {
			return Err(rpc::Error::invalid(format!("inputs.{key}: unknown input")));
		}
	}

	for spec in instrument.inputs {
		let value = submitted
			.get(&spec.key)
			.or_else(|| check.inputs.get(&spec.key))
			.unwrap_or_else(|| spec.default_value());
		if !value.is_finite() || !(spec.hard.min..=spec.hard.max).contains(&value) {
			return Err(rpc::Error::invalid(format!(
				"inputs.{}: expected a finite value from {} to {}",
				spec.key, spec.hard.min, spec.hard.max,
			)));
		}
		inputs.set(&spec.key, if spec.whole { value.round() } else { value });
	}
	Ok(inputs)
}

#[cfg(feature = "server")]
async fn query(db: &impl Read, slug: &str, claim_id: &str) -> rpc::Result<Query<BreakRow>> {
	let case = super::cases::find(db, slug).await?;
	physics(&case, claim_id)?;
	Ok(breaks_for(case.id, claim_id))
}

#[cfg(feature = "server")]
fn breaks_for(case: Id<Case>, claim_id: &str) -> Query<BreakRow> {
	BreakRow::query().filter(|row| row.case_id.eq(case) & row.claim_id.eq(claim_id))
}

#[cfg(feature = "server")]
fn physics<'a>(case: &'a Case, claim_id: &str) -> rpc::Result<&'a PhysicsCheck> {
	validation::slug("claim_id", claim_id).map_err(super::invalid)?;
	let claim = case
		.document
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
