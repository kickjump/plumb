//! The native guest and its HTTP host must agree on the exact server origin.

/// Configured HTTPS origin, or `None` for the development hosts.
pub const SERVER_ORIGIN: Option<&str> = option_env!("PLUMB_SERVER_URL");

/// Build the SDK plugin with the same allowlist as the compiled guest.
/// The generated registrant supplies the development defaults from the manifest.
///
/// # Errors
///
/// Returns a bridge error for invalid plugin options.
#[cfg(feature = "async-host")]
pub fn from_config(
	options: &str,
) -> Result<leptoskit_plugin_http::HttpPlugin, leptoskit_bridge::Error> {
	let Some(origin) = SERVER_ORIGIN else {
		return leptoskit_plugin_http::from_config(options);
	};
	leptoskit_plugin_http::from_config(&with_origin(options, origin)?.to_string())
}

#[cfg(feature = "async-host")]
fn with_origin(options: &str, origin: &str) -> Result<serde_json::Value, leptoskit_bridge::Error> {
	let mut options: serde_json::Value =
		serde_json::from_str(options).map_err(|_| leptoskit_bridge::Error::InvalidArgument)?;
	let origins = options
		.get_mut("origins")
		.ok_or(leptoskit_bridge::Error::InvalidArgument)?;
	*origins = serde_json::json!([origin]);
	Ok(options)
}

#[cfg(all(test, feature = "async-host"))]
mod tests {
	use super::*;

	#[test]
	fn deployment_replaces_both_development_origins_and_preserves_limits() {
		let options =
			r#"{"origins":["http://localhost:3000","http://10.0.2.2:3000"],"timeout_ms":1250}"#;
		let deployed = with_origin(options, "https://plumb.example").unwrap();
		assert_eq!(
			deployed,
			serde_json::json!({"origins":["https://plumb.example"],"timeout_ms":1250})
		);
		assert!(from_config(options).is_ok());
		assert!(leptoskit_plugin_http::from_config(&deployed.to_string()).is_ok());
		assert!(from_config("{}").is_err());
	}
}
