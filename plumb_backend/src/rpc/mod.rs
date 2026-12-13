//! The queries and mutations shared by all Plumb clients.

pub mod breaks;
pub mod cases;
pub mod clips;
pub mod investigations;
pub mod questions;
pub mod walkthrough;

#[cfg(feature = "server")]
mod health;
#[cfg(feature = "server")]
pub use health::*;
#[cfg(feature = "server")]
use leptoskit_rpc as rpc;
#[cfg(feature = "server")]
use plumb_shared::records::MAX_OFFSET;
#[cfg(feature = "server")]
use plumb_shared::records::Page;
#[cfg(feature = "server")]
use plumb_shared::records::PageRequest;
#[cfg(feature = "server")]
use plumb_shared::validation::InvalidField;

#[cfg(feature = "server")]
pub(crate) fn invalid(error: InvalidField) -> rpc::Error {
	rpc::Error::invalid(error.to_string())
}

#[cfg(feature = "server")]
fn page<T>(request: PageRequest, mut items: Vec<T>) -> Page<T> {
	let limit = request.limit as usize;
	let next = request.offset + request.limit;
	let next_offset = (items.len() > limit && next <= MAX_OFFSET).then_some(next);
	items.truncate(limit);
	Page { items, next_offset }
}

// The SDK's wire codec maps built-in 401 and 404 errors to the same ServerError.
// Named refusals preserve the status and code for every generated client.
#[cfg(feature = "server")]
fn sign_in_required() -> rpc::Error {
	rpc::Error::Refused {
		code: "sign_in_required".to_owned(),
		message: "sign in first".to_owned(),
		status: 401,
	}
}

#[cfg(feature = "server")]
pub(crate) fn not_found(record: &str) -> rpc::Error {
	rpc::Error::Refused {
		code: "not_found".to_owned(),
		message: format!("{record} not found"),
		status: 404,
	}
}
