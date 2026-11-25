//! Sign-in on the server, written by `leptoskit generate auth`. It reads the
//! `[auth]` table in `leptoskit.toml`, embedded so the server needs no file
//! at runtime.

use leptoskit::auth::Auth;
use leptoskit::auth::AuthError;
use leptoskit::auth::OnSignUp;
use leptoskit::config::LeptoskitConfig;
use leptoskit::db::Db;
/// The sign-in service. `U` is the table that gets a row for each new
/// account, through its `OnSignUp`.
///
/// Debug builds without SMTP keep every email at `/_leptoskit/mail` instead of sending
/// it, and add `POST /auth/dev/sign-in`, which signs in to any address
/// without a code. Release builds have neither.
///
/// # Errors
///
/// When the auth configuration, encryption keys, or mail settings are invalid.
pub fn service<U: OnSignUp + 'static>(db: &Db) -> Result<Auth, AuthError> {
	let mut config = config()?;
	let smtp = std::env::var_os("AUTH_SMTP_URL").is_some();

	if smtp && let Some(auth) = &mut config.auth {
		auth.mail.smtp_url_env = Some("AUTH_SMTP_URL".into());
		auth.mail.from = Some(std::env::var("AUTH_MAIL_FROM").map_err(|error| {
			AuthError::Config(format!(
				"AUTH_MAIL_FROM is required when using SMTP: {error}"
			))
		})?);
	}

	let builder = Auth::from_config(db, &config)?.on_sign_up::<U>();
	#[cfg(debug_assertions)]
	let builder = if smtp { builder } else { builder.dev_sign_in() };
	builder.build()
}

/// `/.well-known/apple-app-site-association` and
/// `/.well-known/assetlinks.json`, from `[native]`, so the iOS, macOS, and
/// Android apps can use this site's passkeys and sign-in return address.
/// Each is served once `[native]` names the Apple team or the Android
/// signing certificates.
///
/// # Errors
///
/// When `leptoskit.toml` is invalid.
pub fn associations<S>() -> Result<leptoskit::server::axum::Router<S>, AuthError>
where
	S: Clone + Send + Sync + 'static,
{
	Ok(leptoskit::server::app_associations(&config()?.native))
}

fn config() -> Result<LeptoskitConfig, AuthError> {
	LeptoskitConfig::from_toml(
		include_str!("../leptoskit.toml"),
		std::path::Path::new(env!("CARGO_MANIFEST_DIR")),
	)
	.map_err(|error| AuthError::Config(error.to_string()))
}
