//! Evidence: content-addressed records, locally or through the platform API.

use std::fmt::Write as _;
use std::path::Path;

use anyhow::Context;
use anyhow::Result;
use anyhow::bail;
use plumb_core::model::Declared;
use plumb_core::model::Evidence;
use plumb_core::model::EvidenceKind;
use plumb_core::model::Extracted;
use plumb_core::model::Rung;
use plumb_core::model::RungResult;
use plumb_core::model::RungStatus;
use sha2::Digest;
use sha2::Sha256;

/// Largest file accepted, bytes. Matches the platform's limit.
pub const MAX_BYTES: u64 = 100 * 1024 * 1024;

/// Lowercase hex SHA-256.
pub fn sha256_hex(bytes: &[u8]) -> String {
	let digest = Sha256::digest(bytes);
	let mut hex = String::with_capacity(64);
	for byte in digest {
		let _ = write!(hex, "{byte:02x}");
	}
	hex
}

/// Media type and evidence kind from a file extension.
pub fn classify(path: &Path) -> (EvidenceKind, &'static str) {
	let extension = path
		.extension()
		.and_then(|e| e.to_str())
		.unwrap_or_default()
		.to_ascii_lowercase();
	match extension.as_str() {
		"jpg" | "jpeg" => (EvidenceKind::Image, "image/jpeg"),
		"png" => (EvidenceKind::Image, "image/png"),
		"webp" => (EvidenceKind::Image, "image/webp"),
		"heic" => (EvidenceKind::Image, "image/heic"),
		"mp4" => (EvidenceKind::Video, "video/mp4"),
		"mov" => (EvidenceKind::Video, "video/quicktime"),
		"webm" => (EvidenceKind::Video, "video/webm"),
		"mp3" => (EvidenceKind::Audio, "audio/mpeg"),
		"wav" => (EvidenceKind::Audio, "audio/wav"),
		"tif" | "tiff" => (EvidenceKind::Satellite, "image/tiff"),
		"pdf" => (EvidenceKind::Document, "application/pdf"),
		"html" | "htm" => (EvidenceKind::Article, "text/html"),
		"json" => (EvidenceKind::Post, "application/json"),
		_ => (EvidenceKind::Document, "application/octet-stream"),
	}
}

/// The record for `bytes`, with the integrity rung run and the rest left to the platform.
///
/// # Errors
///
/// When the file is empty or too large.
pub fn describe(case_id: &str, path: &Path, bytes: &[u8], declared: Declared) -> Result<Evidence> {
	let size = bytes.len() as u64;
	if size == 0 {
		bail!("{} is empty", path.display());
	}
	if size > MAX_BYTES {
		bail!(
			"{} is {size} bytes; the limit is {MAX_BYTES}",
			path.display()
		);
	}
	let (kind, media_type) = classify(path);
	let sha256 = sha256_hex(bytes);
	Ok(Evidence {
		sha256: sha256.clone(),
		kind,
		media_type: media_type.to_owned(),
		bytes: size,
		case_id: case_id.to_owned(),
		received_at: jiff::Timestamp::now().as_millisecond(),
		declared,
		extracted: Extracted::default(),
		provenance: vec![
			RungResult {
				rung: Rung::Integrity,
				status: RungStatus::Pass,
				note: format!("SHA-256 {sha256} recorded on receipt."),
			},
			RungResult {
				rung: Rung::Metadata,
				status: RungStatus::NotRun,
				note: "Embedded metadata is read by the platform.".to_owned(),
			},
		],
		duplicate_of: None,
	})
}

/// Uploads a file to the platform: `POST {api}/v1/evidence` with the raw bytes as the body,
/// the case and SHA-256 in headers, and the declaration as base64url JSON. The platform
/// hashes the stream itself and rejects the upload if the hashes differ.
///
/// # Errors
///
/// When the file cannot be read, the request fails, or the platform rejects it.
pub fn upload(api: &str, case_id: &str, path: &Path, declared: &Declared) -> Result<Evidence> {
	let bytes = std::fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
	if bytes.is_empty() {
		bail!("{} is empty", path.display());
	}
	if bytes.len() as u64 > MAX_BYTES {
		bail!(
			"{} is larger than the {MAX_BYTES}-byte limit",
			path.display()
		);
	}
	let (_, media_type) = classify(path);
	let url = format!("{}/v1/evidence", api.trim_end_matches('/'));
	let mut response = ureq::post(&url)
		.header("Content-Type", media_type)
		.header("X-Plumb-Case", case_id)
		.header("X-Plumb-Sha256", &sha256_hex(&bytes))
		.header(
			"X-Plumb-Declared",
			&base64url(serde_json::to_string(declared)?.as_bytes()),
		)
		.config()
		.http_status_as_error(false)
		.build()
		.send(&bytes[..])
		.with_context(|| format!("cannot reach {url}"))?;
	let status = response.status();
	let text = response.body_mut().read_to_string()?;
	if !status.is_success() {
		bail!("{url} answered {status}: {text}");
	}
	serde_json::from_str(&text)
		.with_context(|| format!("{url} returned something that is not evidence: {text}"))
}

/// Unpadded base64url, for JSON carried in a header.
fn base64url(bytes: &[u8]) -> String {
	const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
	let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
	for chunk in bytes.chunks(3) {
		let n = (u32::from(chunk[0]) << 16)
			| (u32::from(chunk.get(1).copied().unwrap_or(0)) << 8)
			| u32::from(chunk.get(2).copied().unwrap_or(0));
		for (i, shift) in [18, 12, 6, 0].into_iter().enumerate() {
			if i <= chunk.len() {
				out.push(char::from(ALPHABET[((n >> shift) & 63) as usize]));
			}
		}
	}
	out
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn hashes_and_classifies() {
		assert_eq!(
			sha256_hex(b"abc"),
			"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
		);
		assert_eq!(classify(Path::new("a/clip.MOV")).1, "video/quicktime");
		let record = describe("c", Path::new("x.jpg"), b"jpeg", Declared::default()).unwrap();
		assert_eq!(record.kind, EvidenceKind::Image);
		assert_eq!(record.provenance[0].status, RungStatus::Pass);
		assert!(describe("c", Path::new("x.jpg"), b"", Declared::default()).is_err());
		assert_eq!(base64url(b"{}"), "e30");
		assert_eq!(base64url(b"hello?>"), "aGVsbG8_Pg");
	}
}
