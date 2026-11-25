//! One version and size check for file, RPC, and stored case JSON.

use std::fmt;

use serde::Deserialize;
use serde::Deserializer;
use serde::de;
use serde::de::IgnoredAny;
use serde_json::value::RawValue;
use sha2::Digest;
use sha2::Sha256;

use super::CASE_VERSION;
use super::CaseDocument;
use super::CaseFields;
use super::MIN_CASE_VERSION;
use crate::validation::InvalidField;
use crate::validation::Result;

/// The maximum size of one case's JSON, in bytes.
pub const CASE_JSON_LIMIT: usize = 256 * 1024;

/// Why a case could not be decoded by this reader.
#[derive(Debug, thiserror::Error)]
pub enum CaseDecodeError {
	/// The document's format is newer than this build supports.
	#[error(
		"case format version {0} needs a newer reader (supports through {})",
		CASE_VERSION
	)]
	NewerVersion(u16),
	/// The wire data was invalid.
	#[error(transparent)]
	Invalid(#[from] InvalidField),
}

impl From<CaseDecodeError> for InvalidField {
	fn from(error: CaseDecodeError) -> Self {
		match error {
			CaseDecodeError::NewerVersion(_) => Self::new("version", error.to_string()),
			CaseDecodeError::Invalid(error) => error,
		}
	}
}

impl<'de> Deserialize<'de> for CaseDocument {
	fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
		let json = Box::<RawValue>::deserialize(deserializer)?;
		Self::decode_json(json.get()).map_err(de::Error::custom)
	}
}

impl CaseDocument {
	/// Decodes case JSON and checks its editorial fields and engine inputs.
	///
	/// # Errors
	///
	/// Returns the first invalid field or the case version the reader needs.
	pub fn from_json(json: &str) -> Result<Self> {
		let document = Self::decode_json(json)?;
		document.validate_content()?;
		Ok(document)
	}

	/// Decodes the case wire format with a typed version error. Stored rows were
	/// checked for semantic validity on write; untrusted imports must use [`Self::from_json`].
	///
	/// # Errors
	///
	/// Returns an unsupported version or the first wire format violation.
	pub fn decode_json(json: &str) -> std::result::Result<Self, CaseDecodeError> {
		check_size(json.len())?;
		let header: Header = serde_json::from_str(json)
			.map_err(|error| InvalidField::new("document", error.to_string()))?;
		if header.version > CASE_VERSION {
			return Err(CaseDecodeError::NewerVersion(header.version));
		}
		check_version(header.version)?;
		if header.version == 1 && header.has_extensions {
			return Err(InvalidField::new(
				"version",
				"format version 2 is required for extended investigation sections",
			)
			.into());
		}

		let mut decoder = serde_json::Deserializer::from_str(json);
		let mut track = serde_path_to_error::Track::new();
		let document = CaseFields::deserialize(serde_path_to_error::Deserializer::new(
			&mut decoder,
			&mut track,
		))
		.map_err(|error| InvalidField::new(track.path().to_string(), error.to_string()))?;
		document.validate_version_shape()?;
		Ok(document)
	}

	pub(super) fn validate_version_shape(&self) -> Result {
		match (self.version, self.has_extended_sections()) {
			(1, true) => {
				Err(InvalidField::new(
					"version",
					"format version 2 is required for extended investigation sections or evidence IDs",
				))
			}
			(2, false) => {
				Err(InvalidField::new(
					"version",
					"use format version 1 for a core-only case",
				))
			}
			_ => Ok(()),
		}
	}

	/// SHA-256 of this revision's canonical JSON. Formatting does not change a revision.
	///
	/// # Errors
	///
	/// Returns an error if the document cannot be encoded or exceeds the byte budget.
	pub fn revision(&self) -> Result<String> {
		Ok(format!("{:x}", Sha256::digest(self.encoded()?)))
	}

	pub(super) fn encoded(&self) -> Result<Vec<u8>> {
		let encoded = serde_json::to_vec(self)
			.map_err(|error| InvalidField::new("document", error.to_string()))?;
		check_size(encoded.len())?;
		Ok(encoded)
	}
}

fn check_size(bytes: usize) -> Result {
	if bytes > CASE_JSON_LIMIT {
		return Err(InvalidField::new("document", "case JSON exceeds 256 KiB"));
	}
	Ok(())
}

pub(super) fn check_version(version: u16) -> Result {
	if version > CASE_VERSION {
		return Err(CaseDecodeError::NewerVersion(version).into());
	}
	if version < MIN_CASE_VERSION {
		return Err(InvalidField::new(
			"version",
			format!("oldest supported case format is {MIN_CASE_VERSION}"),
		));
	}
	Ok(())
}

struct Header {
	version: u16,
	has_extensions: bool,
}

impl<'de> Deserialize<'de> for Header {
	fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
		deserializer.deserialize_map(HeaderVisitor)
	}
}

struct HeaderVisitor;

impl<'de> de::Visitor<'de> for HeaderVisitor {
	type Value = Header;

	fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter.write_str("a versioned case object")
	}

	fn visit_map<A: de::MapAccess<'de>>(self, mut map: A) -> std::result::Result<Header, A::Error> {
		let mut version = None;
		let mut has_extensions = false;
		while let Some(key) = map.next_key::<String>()? {
			if key == "version" {
				if version.is_some() {
					return Err(de::Error::duplicate_field("version"));
				}
				version = Some(map.next_value()?);
			} else {
				has_extensions |= matches!(
					key.as_str(),
					"authors" | "ledger" | "precedents" | "walkthrough" | "explainers"
				);
				map.next_value::<IgnoredAny>()?;
			}
		}
		Ok(Header {
			version: version.ok_or_else(|| de::Error::missing_field("version"))?,
			has_extensions,
		})
	}
}
