//! The investigation screens and the data they share.

pub mod case;
mod claim;
mod compute;
mod data;
mod globe;
pub mod home;
pub mod walkthrough;

#[cfg(all(
	target_arch = "wasm32",
	any(
		feature = "native",
		all(feature = "hydrate", not(feature = "extension"))
	)
))]
mod ruler;
