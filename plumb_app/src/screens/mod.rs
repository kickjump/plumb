//! The investigation screens and the data they share.

pub mod case;
mod claim;
#[cfg(all(
	target_arch = "wasm32",
	feature = "hydrate",
	not(feature = "extension")
))]
mod compute;
mod data;
mod globe;
pub mod home;

#[cfg(all(
	target_arch = "wasm32",
	feature = "hydrate",
	not(feature = "extension")
))]
mod ruler;
