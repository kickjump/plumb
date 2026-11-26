//! Walkthrough speech and the audio contract used by players.

use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;
use sha2::Digest;
use sha2::Sha256;

use crate::case::ContraryEvidence;
use crate::case::NO_CONTRARY_EVIDENCE_NOTE;
use crate::case::PlaybackStep;

impl PlaybackStep<'_> {
	/// The exact plain text spoken for this stop, also available for captions.
	///
	/// Authored sentences come first. Each presented explanation is followed
	/// by its own contrary observations in matrix order, including when the
	/// explanation only appears at the generated closing stop.
	pub fn narration_text(&self) -> String {
		let mut parts: Vec<&str> = match self {
			Self::Authored { step, .. } => {
				step.narration
					.iter()
					.map(|sentence| sentence.text.as_str())
					.collect()
			}
			Self::ClosingBalance(_) => Vec::new(),
		};
		let mut text = parts.join(" ");

		for balance in self.balance() {
			if !text.is_empty() {
				text.push(' ');
			}
			text.push_str("Evidence against the explanation “");
			text.push_str(&balance.hypothesis.title);
			text.push_str("”. ");
			match &balance.contrary {
				ContraryEvidence::NoneRecorded => text.push_str(NO_CONTRARY_EVIDENCE_NOTE),
				ContraryEvidence::Rows(rows) => {
					parts.clear();
					parts.extend(rows.iter().map(|row| row.row.observation.text.as_str()));
					text.push_str(&parts.join(" "));
				}
			}
		}

		text
	}
}

/// SHA-256 address of a speech request, including the voice and output format.
///
/// `body` is the exact serialized request containing the text, model and settings.
pub fn narration_clip_hash(voice_id: &str, output_format: &str, body: &[u8]) -> String {
	let mut digest = Sha256::new();
	digest.update(b"plumb/elevenlabs/speech/v1");

	for field in [voice_id.as_bytes(), output_format.as_bytes(), body] {
		digest.update((field.len() as u64).to_be_bytes());
		digest.update(field);
	}

	format!("{:x}", digest.finalize())
}

/// Identifies exact playback text independently of the voice that recorded it.
pub fn narration_text_hash(text: &str) -> String {
	format!("{:x}", Sha256::digest(text))
}

/// Addresses immutable audio even when repeating synthesis produces different bytes.
pub fn narration_audio_hash(request_hash: &str, audio: &[u8]) -> String {
	let mut digest = Sha256::new();
	digest.update(request_hash);
	digest.update(audio);
	format!("{:x}", digest.finalize())
}

/// Audio availability for a specific case revision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WalkthroughAudioManifest {
	/// The exact revision whose playback order is described.
	pub revision: String,
	/// One optional clip hash per stop in `walkthrough_playback()` order.
	pub clips: Vec<Option<String>>,
}

/// The owner's request to preview or synthesize walkthrough speech.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NarrateWalkthrough {
	/// Slug of a case owned by the caller.
	pub slug: String,
	/// Return a quote without sending text to the speech provider.
	pub dry_run: bool,
	/// Quote token returned by the dry run, required when synthesizing.
	pub confirmation: Option<String>,
}

/// What is already recorded and what this request would send or has sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NarrationQuote {
	/// Characters in distinct missing requests at the start of the operation.
	pub characters_to_send: usize,
	/// Characters in distinct requests already stored at the start of the operation.
	pub characters_already_stored: usize,
	/// Disclosure the owner sees before approving narration.
	pub disclosure: String,
	/// Single-use approval issued by a dry run.
	pub confirmation: Option<String>,
	/// UTC Unix timestamp when the approval expires.
	pub confirmation_expires_at: Option<i64>,
	/// Playback stops with an in-flight request or a prior attempt that might have been billed.
	pub deferred: Vec<DeferredNarration>,
}

/// A stop that is omitted from the quoted synthesis.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeferredNarration {
	/// Zero-based index in playback order.
	pub stop: usize,
	/// UTC Unix timestamp when another attempt can be previewed.
	pub retry_at: i64,
}

/// The same-origin audio URL for a case slug and a hash returned in its manifest.
pub fn walkthrough_audio_path(slug: &str, hash: &str) -> String {
	format!("/walkthrough-audio/{slug}/{hash}.mp3")
}
