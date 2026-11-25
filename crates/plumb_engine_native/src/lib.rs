//! Versioned bridge calls for the physics engine in Plumb's native hosts.

#[cfg(feature = "async-host")]
pub mod host;

#[cfg(all(feature = "guest", target_arch = "wasm32"))]
pub mod guest;

use leptoskit_bridge::MethodId;

/// The name registered by every native host.
pub const NAME: &str = "engine";

const EVALUATE: MethodId = MethodId(1);
const SEARCH: MethodId = MethodId(2);
const SCAN: MethodId = MethodId(3);
const SAMPLE_BATCH: usize = 4;
