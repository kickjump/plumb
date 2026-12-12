//! Validate the native origin before compiling either side of the bridge.

fn main() -> Result<(), &'static str> {
	println!("cargo:rerun-if-env-changed=PLUMB_SERVER_URL");
	let Some(value) = std::env::var_os("PLUMB_SERVER_URL") else {
		return Ok(());
	};
	let invalid = "PLUMB_SERVER_URL must be an HTTPS origin such as https://plumb.example";
	let value = value.to_str().ok_or(invalid)?;
	let url = url::Url::parse(value).map_err(|_| invalid)?;
	let origin = url.origin().ascii_serialization();
	if url.scheme() != "https" || value.strip_suffix('/').unwrap_or(value) != origin {
		return Err(invalid);
	}
	println!("cargo:rustc-env=PLUMB_SERVER_URL={origin}");
	Ok(())
}
