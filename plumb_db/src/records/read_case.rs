//! Case projections that keep version failures local to a single document.

use leptoskit_db::__private::shape::Selected;
use leptoskit_db::__private::shape::decode_column;
use leptoskit_db::DecodeError;
use leptoskit_db::Id;
use leptoskit_db::Shape;
use leptoskit_db::Table;
use leptoskit_db::Value;
use plumb_shared::case::CaseDecodeError;
use plumb_shared::case::CaseDocument;

use super::Case;

/// Case identity for links that only need a slug.
#[derive(Shape)]
#[db(from = Case)]
pub struct CaseLink {
	/// Linked row.
	pub id: Id<Case>,
	/// Slug recorded on the row.
	pub slug: String,
}

/// A case row whose document can fail to decode independently of the query.
pub struct ReadCase {
	/// Row that owns this document.
	pub id: Id<Case>,
	/// Visibility from the stored release state.
	pub public: bool,
	/// Decoded wire document or the reason it could not be read.
	pub document: Result<CaseDocument, CaseDecodeError>,
}

impl Shape for ReadCase {
	type From = Case;

	fn selection() -> Vec<Selected> {
		let columns = Case::columns();
		vec![
			Selected::column(columns.id),
			Selected::column(columns.public),
			Selected::column(columns.document),
		]
	}

	fn from_values(values: Vec<Value>) -> leptoskit_db::Result<Self> {
		let mut values = values.into_iter();
		let id = decode_column(&mut values, "cases", "id")?;
		let public = decode_column(&mut values, "cases", "public")?;
		let json = match values.next() {
			Some(Value::Text(json)) => json,
			Some(Value::Json(json)) => json.to_string(),
			_ => {
				return Err(DecodeError::custom("expected case JSON")
					.at("cases", "document")
					.into());
			}
		};
		let document = CaseDocument::decode_json(&json);
		Ok(Self {
			id,
			public,
			document,
		})
	}
}
