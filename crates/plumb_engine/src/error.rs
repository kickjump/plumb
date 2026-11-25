//! Typed errors. The engine never panics on bad input; it returns one of these.

use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;
use thiserror::Error;

/// Everything that can go wrong when asking the engine a question.
///
/// Messages are written for a person, not a programmer, because the app shows
/// them next to the dial that caused them.
#[derive(Debug, Clone, PartialEq, Error, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EngineError {
	/// The instrument id is not one this engine knows.
	#[error("there is no instrument called \"{id}\"")]
	UnknownInstrument {
		/// The id that was asked for.
		id: String,
	},
	/// An input key was supplied that the instrument does not use.
	#[error("the instrument \"{instrument}\" has no input called \"{key}\"")]
	UnknownInput {
		/// The instrument that was asked.
		instrument: String,
		/// The unrecognised key.
		key: String,
	},
	/// A value was not a finite number.
	#[error("the value for \"{key}\" is not a finite number")]
	NotFinite {
		/// The input key.
		key: String,
	},
	/// A value is outside what physics or geometry allows for that input.
	#[error("{key} = {value} is outside the allowed range {min} to {max}")]
	OutOfRange {
		/// The input key.
		key: String,
		/// The value supplied (SI units).
		value: f64,
		/// The smallest allowed value (SI units).
		min: f64,
		/// The largest allowed value (SI units).
		max: f64,
	},
	/// Each value is allowed on its own, but the combination makes no sense.
	#[error("{reason}")]
	Inconsistent {
		/// What does not fit together, in plain words.
		reason: String,
	},
	/// A request for an analysis (break point or robustness) was malformed.
	#[error("{reason}")]
	InvalidRequest {
		/// What is wrong with the request.
		reason: String,
	},
}

impl EngineError {
	pub(crate) fn inconsistent(reason: impl Into<String>) -> Self {
		Self::Inconsistent {
			reason: reason.into(),
		}
	}

	pub(crate) fn invalid_request(reason: impl Into<String>) -> Self {
		Self::InvalidRequest {
			reason: reason.into(),
		}
	}
}

/// Result alias used across the crate.
pub type Result<T> = core::result::Result<T, EngineError>;
