//! Validation shared by case documents and RPC inputs.

use thiserror::Error;

/// A rejected field and the reason it was rejected.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{field}: {message}")]
pub struct InvalidField {
	/// Path to the field, including collection indices or keys.
	pub field: String,
	/// Why the value was rejected.
	pub message: String,
}

impl InvalidField {
	/// Creates an error for a specific field.
	pub fn new(field: impl Into<String>, message: impl Into<String>) -> Self {
		Self {
			field: field.into(),
			message: message.into(),
		}
	}
}

/// Composes checks that return a field name and a reason.
pub type Result<T = ()> = std::result::Result<T, InvalidField>;

/// Maximum URL length in bytes.
pub const URL_LIMIT: usize = 2048;

/// Checks a nonblank string against a byte limit.
///
/// # Errors
///
/// Returns an error if the string is blank, contains a NUL, or exceeds the limit.
pub fn text(field: &str, value: &str, max: usize) -> Result {
	if value.trim().is_empty() || value.contains('\0') || value.len() > max {
		return Err(InvalidField::new(
			field,
			format!("expected nonblank text of at most {max} bytes, without NULs"),
		));
	}

	Ok(())
}

/// Checks optional nonblank text against a byte limit.
///
/// # Errors
///
/// Returns an error if a supplied value fails the text check.
pub fn optional_text(field: &str, value: Option<&str>, max: usize) -> Result {
	if let Some(value) = value {
		text(field, value, max)?;
	}

	Ok(())
}

/// Checks that a value is an absolute HTTP(S) URL without embedded credentials.
///
/// # Errors
///
/// Returns an error when the URL is malformed or unsupported.
pub fn web_url(field: &str, value: &str) -> Result {
	text(field, value, URL_LIMIT)?;

	if !(value.starts_with("https://") || value.starts_with("http://"))
		|| value.chars().any(|c| c.is_whitespace() || c.is_control())
		|| value.contains('\\')
		|| !url::Url::parse(value).is_ok_and(|url| {
			url.has_host() && url.username().is_empty() && url.password().is_none()
		}) {
		return Err(InvalidField::new(
			field,
			"expected an absolute HTTP or HTTPS URL without credentials",
		));
	}

	Ok(())
}

/// Checks a lowercase identifier made up of hyphen-separated ASCII alphanumeric segments.
///
/// # Errors
///
/// Returns an error if the identifier is empty, malformed, or longer than 80 bytes.
pub fn slug(field: &str, value: &str) -> Result {
	text(field, value, 80)?;

	if !value.split('-').all(|part| {
		!part.is_empty()
			&& part
				.bytes()
				.all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
	}) {
		return Err(InvalidField::new(
			field,
			"expected lowercase letters and digits separated by single hyphens",
		));
	}

	Ok(())
}

/// Checks that a number is finite and within inclusive bounds.
///
/// # Errors
///
/// Returns an error naming the field if the number falls outside the bounds.
pub fn number(field: &str, value: f64, min: f64, max: f64) -> Result {
	if !(min..=max).contains(&value) {
		return Err(InvalidField::new(
			field,
			format!("expected a finite number between {min} and {max}"),
		));
	}

	Ok(())
}
