//! Stored speech, case references, and the ledger that bounds synthesis.

use leptoskit_auth::Account;
use leptoskit_db::Id;
use leptoskit_db::table;

use super::Case;

#[cfg(feature = "server")]
mod store;
#[cfg(feature = "server")]
pub use store::*;

/// One immutable audio object, or a reservation for its generation.
#[table(name = "walkthrough_audio", index(claim))]
pub struct WalkthroughAudio {
	pub id: Id<WalkthroughAudio>,
	/// SHA-256 of the request that produced this clip.
	#[db(unique, min_len = 64, max_len = 64)]
	pub hash: String,
	/// The provider's stock voice ID.
	pub voice_id: String,
	/// The provider's model identifier.
	pub model: String,
	/// The provider's audio encoding.
	pub output_format: String,
	/// Number of Unicode scalar values in the utterance.
	pub characters: i64,
	/// Set before contacting the provider. An ambiguous failure must not be replayed.
	pub attempted: bool,
	/// Token of the job that reserved an unfinished clip.
	pub claim: Option<String>,
	/// Unix timestamp at which an unsent reservation can be taken over.
	pub expires_at: Option<i64>,
	/// MP3 bytes once the provider has completed the request.
	pub audio: Option<Vec<u8>>,
}

/// The recording a case has been given for particular playback text.
#[table(name = "case_walkthrough_audio", unique(case_id, text_hash))]
pub struct CaseWalkthroughAudio {
	pub id: Id<CaseWalkthroughAudio>,
	/// Case whose owner selected narration.
	#[db(on_delete = cascade)]
	pub case_id: Id<Case>,
	/// SHA-256 of the exact spoken text.
	pub text_hash: String,
	/// The completed audio object.
	#[db(on_delete = cascade)]
	pub clip_id: Id<WalkthroughAudio>,
}

/// A job currently held by an account.
#[table(name = "walkthrough_narration_leases", on_account_merge = keep_survivor)]
pub struct NarrationLease {
	pub id: Id<NarrationLease>,
	/// Account running the job.
	#[db(unique, on_delete = cascade)]
	pub account: Id<Account>,
	/// Identifies this job when updating reservations.
	pub token: String,
	/// Unix timestamp when the account can start another job after a crash.
	pub expires_at: i64,
}

/// Characters charged before outbound attempts, by UTC day and account.
#[table(name = "walkthrough_narration_usage", unique(day, account))]
pub struct NarrationUsage {
	pub id: Id<NarrationUsage>,
	/// UTC date in YYYY-MM-DD form.
	pub day: String,
	/// Account UUID in text form. Deleting an account cannot reset server usage.
	pub account: String,
	/// Characters reserved for provider attempts on this day.
	pub characters: i64,
}
