//! Audio availability for a walkthrough the caller can read.

use leptoskit_rpc as rpc;
use plumb_shared::narration::WalkthroughAudioManifest;

/// Returns one optional audio hash per playback stop in the current case revision.
#[rpc::api(tag = "walkthrough")]
#[rpc::query]
pub async fn walkthrough_audio(
	cx: &rpc::QueryCx,
	slug: String,
) -> rpc::Result<WalkthroughAudioManifest> {
	let (case, _, document) = super::cases::find(cx.db(), &slug).await?;
	crate::narration::manifest(cx.db(), case, &document).await
}
