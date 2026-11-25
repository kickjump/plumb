//! Sign-in screens, written by `leptoskit generate auth`. They're yours:
//! restyle them, reword them, or rewrite them. Running the generator again
//! never replaces a file you've changed unless you pass `--force`.
//!
//! They're built only on `leptoskit::auth::client`, so the same screens work
//! in the browser and in native apps. Create them once when the app starts,
//! in the reactive owner that holds the app's `QueryClient`:
//!
//! ```ignore
//! leptoskit::query::QueryClient::new().provide();
//! auth::provide();
//! ```
mod devices;
mod security;
mod sign_in;

pub use devices::Devices;
use leptoskit::leptos::prelude::provide_context;
use leptoskit::leptos::prelude::use_context;
pub use security::Security;
pub use sign_in::SignIn;

/// The sign-in screens, shared through context by [`provide`].
#[derive(Clone, Copy)]
pub struct Screens {
	/// The email-and-code sign-in screen.
	pub sign_in: SignIn,
	/// The "where you're signed in" screen.
	pub devices: Devices,
	/// The security screen: passkeys, the authenticator app, and connected
	/// accounts.
	pub security: Security,
}

/// Creates the sign-in screens in the current reactive owner, which needs a
/// `QueryClient`, and shares them with everything rendered beneath it.
pub fn provide() -> Screens {
	let sign_in = SignIn::new();
	let screens = Screens {
		sign_in,
		devices: Devices::new(move || sign_in.is_signed_in()),
		security: Security::new(move || sign_in.is_signed_in()),
	};
	provide_context(screens);
	screens
}

/// The screens [`provide`] created.
///
/// # Panics
///
/// When [`provide`] hasn't run in a reactive owner above this one.
pub fn screens() -> Screens {
	use_context::<Screens>().expect("call `auth::provide()` when the app starts")
}

/// Account controls, when this tree has authentication.
pub(crate) fn current() -> Option<Screens> {
	use_context()
}
