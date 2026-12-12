//! Sign-in and live RPC share the site's public origin.

use std::net::SocketAddr;

use leptoskit::auth::Auth;
use leptoskit::auth::AuthError;
use leptoskit::auth::OnSignUp;
use leptoskit::config::LeptoskitConfig;
use leptoskit::db::Db;

/// Resolve deployment settings once, before opening the database.
pub fn config(address: SocketAddr) -> Result<LeptoskitConfig, AuthError> {
	let mut config = LeptoskitConfig::from_toml(
		include_str!("../leptoskit.toml"),
		std::path::Path::new(env!("CARGO_MANIFEST_DIR")),
	)
	.map_err(|error| AuthError::Config(error.to_string()))?;
	let auth = config
		.auth
		.as_mut()
		.ok_or_else(|| AuthError::Config("missing [auth]".into()))?;
	let public_origin = match std::env::var("LEPTOSKIT_PUBLIC_ORIGIN") {
		Ok(value) => Some(value),
		Err(std::env::VarError::NotPresent) => auth.origin.take(),
		Err(_) => return Err(AuthError::Config("invalid LEPTOSKIT_PUBLIC_ORIGIN".into())),
	};
	auth.origin = origin(public_origin.as_deref(), address)?;
	if std::env::var_os("AUTH_SMTP_URL").is_some() {
		auth.mail.smtp_url_env = Some("AUTH_SMTP_URL".into());
		auth.mail.from =
			Some(std::env::var("AUTH_MAIL_FROM").map_err(|_| {
				AuthError::Config("AUTH_MAIL_FROM is required when using SMTP".into())
			})?);
	} else if !address.ip().is_loopback()
		|| auth
			.origin
			.as_deref()
			.is_some_and(|s| s.starts_with("https://"))
	{
		// The SDK's development mailbox exposes every sign-in code.
		return Err(AuthError::Config(
			"a public server requires AUTH_SMTP_URL and AUTH_MAIL_FROM".into(),
		));
	}
	config
		.validate()
		.map_err(|error| AuthError::Config(error.to_string()))?;
	Ok(config)
}

fn origin(value: Option<&str>, address: SocketAddr) -> Result<Option<String>, AuthError> {
	let invalid = || {
		AuthError::Config(
			"LEPTOSKIT_PUBLIC_ORIGIN must be an HTTPS origin such as https://plumb.example".into(),
		)
	};
	let local = address.ip().is_loopback();
	let Some(value) = value else {
		return if local { Ok(None) } else { Err(invalid()) };
	};
	let url = url::Url::parse(value).map_err(|_| invalid())?;
	let origin = url.origin().ascii_serialization();
	let development = local
		&& url.scheme() == "http"
		&& matches!(url.host_str(), Some("localhost" | "127.0.0.1"));
	if (!development && url.scheme() != "https")
		|| value.strip_suffix('/').unwrap_or(value) != origin
	{
		return Err(invalid());
	}
	Ok(Some(origin))
}

/// Each new account receives its application row through `OnSignUp`.
pub fn service<U: OnSignUp + 'static>(
	db: &Db,
	config: &LeptoskitConfig,
) -> Result<Auth, AuthError> {
	let builder = Auth::from_config(db, config)?.on_sign_up::<U>();
	#[cfg(debug_assertions)]
	let builder = if config
		.auth
		.as_ref()
		.is_some_and(|auth| auth.mail.smtp_url_env.is_none())
	{
		builder.dev_sign_in()
	} else {
		builder
	};
	builder.build()
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn public_listeners_require_a_single_https_origin() {
		let address = SocketAddr::from(([0, 0, 0, 0], 8080));
		assert_eq!(
			origin(Some("https://plumb.example:8443/"), address)
				.unwrap()
				.as_deref(),
			Some("https://plumb.example:8443")
		);
		assert!(origin(None, address).is_err());
		for invalid in [
			"",
			"http://plumb.example",
			"http://localhost:3000",
			"https://user@plumb.example",
			"https://plumb.example/path",
			"https://plumb.example?x",
			"https://plumb.example#x",
			"https://plumb.example/../",
			"https://plumb.example\n",
		] {
			assert!(origin(Some(invalid), address).is_err(), "{invalid:?}");
		}
	}

	#[test]
	fn development_can_still_use_the_page_origin_or_local_http() {
		let address = SocketAddr::from(([127, 0, 0, 1], 3000));
		assert_eq!(origin(None, address).unwrap(), None);
		for local in ["http://localhost:3000", "http://127.0.0.1:3000"] {
			assert_eq!(
				origin(Some(local), address).unwrap().as_deref(),
				Some(local)
			);
		}
		assert!(origin(Some("http://localhost.example"), address).is_err());
	}
}
