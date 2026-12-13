//! Evaluate investigations anonymously or keep a private library when signed in.

#[cfg(feature = "server")]
use leptoskit::auth::SignedIn;
#[cfg(feature = "server")]
use leptoskit::db::Id;
#[cfg(feature = "server")]
use leptoskit::db::Json;
use leptoskit_rpc as rpc;
#[cfg(feature = "server")]
use plumb_db::Investigation as InvestigationRow;
#[cfg(feature = "server")]
use plumb_db::NewInvestigation;
use plumb_shared::investigation::Investigation;
use plumb_shared::investigation::Report;
#[cfg(feature = "server")]
use plumb_shared::investigation::evaluate;
use serde::Deserialize;
use serde::Serialize;
use uuid::Uuid;

/// An investigation in the signed-in person's library.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "server", derive(schemars::JsonSchema))]
pub struct SavedInvestigation {
	/// Stable identifier for replacing or deleting this investigation.
	pub id: Uuid,
	/// The saved inputs, including all scenarios and evidence.
	pub case: Investigation,
}

#[cfg(feature = "server")]
impl From<InvestigationRow> for SavedInvestigation {
	fn from(row: InvestigationRow) -> Self {
		Self {
			id: row.id.uuid(),
			case: row.document.0,
		}
	}
}

/// Tests a set of scenarios without saving the investigation.
#[rpc::api(tag = "investigations")]
#[rpc::query]
pub async fn evaluate_investigation(
	_cx: &rpc::QueryCx,
	case: Investigation,
) -> rpc::Result<Report> {
	evaluate(&case).map_err(rpc::Error::invalid)
}

/// Lists the caller's investigations, most recently edited first.
#[rpc::api(tag = "investigations")]
#[rpc::query]
pub async fn list_investigations(cx: &rpc::QueryCx) -> rpc::Result<Vec<SavedInvestigation>> {
	cx.get::<SignedIn>().ok_or_else(super::sign_in_required)?;
	let rows = InvestigationRow::query()
		.order_by(|row| row.updated_at.desc())
		.order_by(|row| row.id.desc())
		.all(cx.db())
		.await?;
	Ok(rows.into_iter().map(SavedInvestigation::from).collect())
}

/// Creates an investigation or replaces an existing one owned by the caller.
#[rpc::api(tag = "investigations")]
#[rpc::mutation]
pub async fn save_investigation(
	cx: &rpc::MutationCx,
	id: Option<Uuid>,
	case: Investigation,
) -> rpc::Result<SavedInvestigation> {
	let me = cx.get::<SignedIn>().ok_or_else(super::sign_in_required)?;
	evaluate(&case).map_err(rpc::Error::invalid)?;
	let row = if let Some(id) = id {
		let mut row = InvestigationRow::find(cx.tx(), Id::from_uuid(id))
			.await?
			.ok_or_else(|| super::not_found("investigation"))?;
		row.document = Json(case);
		row.save(cx.tx()).await?;
		row
	} else {
		NewInvestigation {
			owner_id: me.account,
			document: Json(case),
		}
		.insert(cx.tx())
		.await?
	};
	Ok(row.into())
}

/// Deletes an investigation owned by the caller, returning true on success.
#[rpc::api(tag = "investigations")]
#[rpc::mutation]
pub async fn delete_investigation(cx: &rpc::MutationCx, id: Uuid) -> rpc::Result<bool> {
	cx.get::<SignedIn>().ok_or_else(super::sign_in_required)?;
	let count = InvestigationRow::query()
		.filter(|row| row.id.eq(Id::from_uuid(id)))
		.destroy(cx.tx())
		.await?;
	if count == 0 {
		return Err(super::not_found("investigation"));
	}
	Ok(true)
}
