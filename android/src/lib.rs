//! Platform host registration generated from this runner's dependencies.
#![cfg(target_os = "android")]

// LeptosKit discovers the Kotlin plugins through their Cargo metadata.
use leptoskit_plugin_passkeys as _;
use leptoskit_plugin_secure_store as _;
use leptoskit_plugin_web_auth as _;

include!(concat!(
	env!("CARGO_MANIFEST_DIR"),
	"/../.leptoskit/android/registrant.rs"
));
