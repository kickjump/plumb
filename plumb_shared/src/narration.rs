//! Walkthrough speech and the audio contract used by players.

use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;
use sha2::Digest;
use sha2::Sha256;

use crate::case::ContraryEvidence;
use crate::case::HypothesisBalance;
use crate::case::NO_CONTRARY_EVIDENCE_NOTE;
use crate::case::PlaybackStep;

impl PlaybackStep<'_> {
	/// The exact plain text spoken for this stop, also available for captions.
	///
	/// Equal to the texts of [`Self::spoken_units`] joined by one space.
	pub fn narration_text(&self) -> String {
		self.spoken_units()
			.into_iter()
			.map(|unit| unit.text)
			.collect::<Vec<_>>()
			.join(" ")
	}

	/// One unit of speech for each step the player shows at this playback step.
	///
	/// An authored stop contributes its own sentences and then, when it
	/// presents explanations, the inserted "What doesn't fit" step. A
	/// non-empty closing balance contributes one unit.
	pub fn spoken_units(&self) -> Vec<SpokenUnit> {
		match self {
			Self::Authored { step, balance } => {
				let authored = step
					.narration
					.iter()
					.map(|sentence| sentence.text.as_str())
					.collect::<Vec<_>>()
					.join(" ");
				let mut units = Vec::with_capacity(2);
				if !authored.is_empty() {
					units.push(SpokenUnit {
						kind: SpokenUnitKind::Authored,
						text: authored,
					});
				}
				if !balance.is_empty() {
					units.push(SpokenUnit {
						kind: SpokenUnitKind::Insert,
						text: balance_text(balance),
					});
				}
				units
			}
			Self::ClosingBalance(balance) => {
				if balance.is_empty() {
					Vec::new()
				} else {
					vec![SpokenUnit {
						kind: SpokenUnitKind::Closing,
						text: balance_text(balance),
					}]
				}
			}
		}
	}
}

/// One unit of speech, matching one step the player shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpokenUnit {
	/// Which shown step this is.
	pub kind: SpokenUnitKind,
	/// The exact plain text to speak. Never empty.
	pub text: String,
}

/// The kind of shown step a spoken unit belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SpokenUnitKind {
	/// The author's own stop.
	Authored,
	/// The contrary evidence inserted after an author's stop.
	Insert,
	/// The closing balance at the end of the sequence.
	Closing,
}

fn balance_text(balances: &[HypothesisBalance<'_>]) -> String {
	let mut text = String::new();

	for balance in balances {
		if !text.is_empty() {
			text.push(' ');
		}
		text.push_str("Evidence against the explanation “");
		text.push_str(&balance.hypothesis.title);
		text.push_str("”. ");
		match &balance.contrary {
			ContraryEvidence::NoneRecorded => text.push_str(NO_CONTRARY_EVIDENCE_NOTE),
			ContraryEvidence::Rows(rows) => {
				let rows_text = rows
					.iter()
					.map(|row| row.row.observation.text.as_str())
					.collect::<Vec<_>>()
					.join(" ");
				text.push_str(&rows_text);
			}
		}
	}

	text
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
///
/// One entry per step the player shows, in playback order: the author's stop,
/// the contrary evidence inserted after it, or the closing balance. Each entry
/// names its playback step and kind so the audio lines up with the screen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WalkthroughAudioManifest {
	/// The exact revision whose playback order is described.
	pub revision: String,
	/// One entry per shown step in playback order.
	pub clips: Vec<WalkthroughAudioClip>,
}

/// Audio for one step the player shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WalkthroughAudioClip {
	/// Index into `walkthrough_playback().steps`.
	pub step_index: usize,
	/// The kind of shown step this clip speaks for.
	pub kind: SpokenUnitKind,
	/// Audio address of the recorded clip, or `None` until it is recorded.
	pub hash: Option<String>,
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

#[cfg(test)]
mod tests {
	use serde_json::Value;
	use serde_json::json;

	use super::*;
	use crate::case::CaseDocument;

	const STARSHIP: &str = include_str!("../../cases/starship-flight-15.json");
	const HARBOUR: &str = include_str!("../tests/fixtures/harbour-sound.json");

	#[test]
	fn narration_text_is_the_spoken_units_joined_for_starship_and_harbour() {
		let starship = CaseDocument::from_json(STARSHIP).unwrap();
		assert_units_join_narration_text(&starship);

		let mut harbour: Value = serde_json::from_str(HARBOUR).unwrap();
		harbour["walkthrough"] = harbour_walkthrough();
		let harbour = CaseDocument::from_json(&harbour.to_string()).unwrap();
		assert_units_join_narration_text(&harbour);

		let kinds = harbour
			.walkthrough_playback()
			.unwrap()
			.unwrap()
			.steps
			.iter()
			.map(|step| {
				step.spoken_units()
					.iter()
					.map(|unit| unit.kind)
					.collect::<Vec<_>>()
			})
			.collect::<Vec<_>>();
		assert_eq!(
			kinds,
			vec![
				vec![SpokenUnitKind::Authored, SpokenUnitKind::Insert],
				vec![SpokenUnitKind::Closing],
			]
		);
	}

	fn assert_units_join_narration_text(document: &CaseDocument) {
		let playback = document.walkthrough_playback().unwrap().unwrap();
		for step in &playback.steps {
			let units = step.spoken_units();
			assert!(units.iter().all(|unit| !unit.text.is_empty()));
			assert_eq!(
				step.narration_text(),
				units
					.iter()
					.map(|unit| unit.text.as_str())
					.collect::<Vec<_>>()
					.join(" ")
			);
		}
	}

	fn harbour_walkthrough() -> Value {
		json!({
			"title": "The sound across the harbour",
			"steps": [{
				"id": "signal",
				"camera": {
					"place": {"label": "Outer harbour", "point": {"lat_deg": 0.0, "lon_deg": 0.0}},
					"height_m": 100.0,
					"heading_deg": 0.0,
					"tilt_deg": 20.0
				},
				"moment": "2026-01-05T12:00:00Z",
				"caption": "A flash, then a sound.",
				"narration": [
					{"text": "A flash preceded the sound.", "source_ids": ["field-notes"]},
					{"text": "The delay matches the ferry's distance.", "source_ids": ["field-notes"]}
				],
				"duration_ms": 8000,
				"hypothesis_ids": ["ferry"]
			}]
		})
	}
}
