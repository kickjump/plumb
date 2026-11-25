//! Platform host registration generated from this runner's dependencies.
#![cfg(target_os = "linux")]

// Passkeys carry Linux capability metadata for the registrant generator.
use leptoskit_plugin_passkeys as _;

include!(concat!(
	env!("CARGO_MANIFEST_DIR"),
	"/../.leptoskit/linux/registrant.rs"
));
