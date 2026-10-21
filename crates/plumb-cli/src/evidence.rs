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

/// Uploads a file to the platform (`POST {api}/v1/evidence`, multipart) and returns its record.
///
/// # Errors
///
/// When the file cannot be read, the request fails, or the platform rejects it.
pub fn upload(api: &str, case_id: &str, path: &Path, declared: &Declared) -> Result<Evidence> {
	let bytes = std::fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
	if bytes.len() as u64 > MAX_BYTES {
		bail!(
			"{} is larger than the {MAX_BYTES}-byte limit",
			path.display()
		);
	}
	let (_, media_type) = classify(path);
	let name = path
		.file_name()
		.and_then(|n| n.to_str())
		.unwrap_or("upload");
	let boundary = format!("plumb-{}", &sha256_hex(name.as_bytes())[..24]);
	let mut body = Vec::with_capacity(bytes.len() + 1024);
	let mut field = |headers: String, content: &[u8]| {
		body.extend_from_slice(format!("--{boundary}\r\n{headers}\r\n\r\n").as_bytes());
		body.extend_from_slice(content);
		body.extend_from_slice(b"\r\n");
	};
	field(
		"Content-Disposition: form-data; name=\"caseId\"".to_owned(),
		case_id.as_bytes(),
	);
	field(
		"Content-Disposition: form-data; name=\"declared\"\r\nContent-Type: application/json"
			.to_owned(),
		serde_json::to_string(declared)?.as_bytes(),
	);
	field(
		format!(
			"Content-Disposition: form-data; name=\"file\"; filename=\"{}\"\r\nContent-Type: {media_type}",
			name.replace('"', "")
		),
		&bytes,
	);
	body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());

	let url = format!("{}/v1/evidence", api.trim_end_matches('/'));
	let mut response = ureq::post(&url)
		.header(
			"Content-Type",
			&format!("multipart/form-data; boundary={boundary}"),
		)
		.config()
		.http_status_as_error(false)
		.build()
		.send(&body[..])
		.with_context(|| format!("cannot reach {url}"))?;
	let status = response.status();
	let text = response.body_mut().read_to_string()?;
	if !status.is_success() {
		bail!("{url} answered {status}: {text}");
	}
	serde_json::from_str(&text)
		.with_context(|| format!("{url} returned something that is not evidence: {text}"))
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
	}
}
