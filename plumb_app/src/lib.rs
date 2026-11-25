//! One application shared by the browser, server, and native runners.

pub mod auth;
pub mod globe;
mod screens;
pub mod ui;
// The router plugin regenerates this module with its own formatter.
#[rustfmt::skip]
pub mod routes;
#[cfg(feature = "extension")]
mod extension;

/// Where native apps find the server; browsers use the page's own origin.
/// An Android emulator reaches the computer running `leptoskit dev` at
/// `http://10.0.2.2:3000`. Change this to your site's origin before you ship.
pub const SERVER: &str = "http://localhost:3000";

/// Starts the query cache and sign-in screens in the current reactive owner.
pub fn provide() {
	ui::theme::init();
	leptoskit::query::QueryClient::new().provide();
	auth::provide();
	globe::provide();
}

/// The browser and server adapter for the same application tree.
#[cfg(feature = "web")]
#[leptos::component]
pub fn App() -> impl leptos::prelude::IntoView {
	use leptos::prelude::*;

	provide();
	let navigation = {
		#[cfg(target_arch = "wasm32")]
		{
			routes::Navigation::from_browser()
				.unwrap_or_else(|_| routes::Navigation::new(routes::Route::Home))
		}
		#[cfg(not(target_arch = "wasm32"))]
		{
			#[cfg(feature = "ssr")]
			{
				leptoskit_router::ssr::navigation_from_request::<routes::Route>()
					.unwrap_or_else(|_| routes::Navigation::new(routes::Route::Home))
			}
			#[cfg(not(feature = "ssr"))]
			{
				routes::Navigation::new(routes::Route::Home)
			}
		}
	};

	#[cfg(all(target_arch = "wasm32", not(feature = "extension")))]
	globe::bind_viewport({
		let navigation = navigation.clone();
		move || {
			matches!(
				navigation.current(),
				routes::Route::Home
					| routes::Route::CaseRoute(_)
					| routes::Route::ClaimRoute(_)
					| routes::Route::WalkthroughRoute(_)
			)
		}
	});

	let screen = Suspense(
		SuspenseProps::builder()
			.children(TypedChildren::to_children(move || {
				leptoskit::web::screen(move || navigation.render())
			}))
			.build(),
	);
	#[cfg(not(feature = "extension"))]
	{
		(leptoskit::web::render(globe::GlobeViewport()), screen)
	}
	#[cfg(feature = "extension")]
	screen
}

/// The complete HTML document sent by the SSR server.
#[cfg(feature = "web")]
pub fn shell(options: leptos::config::LeptosOptions) -> impl leptos::prelude::IntoView {
	use leptos::prelude::*;

	leptos::view! {
		<!DOCTYPE html>
		<html lang="en" data-lk-appearance="light">
			<head>
				<meta charset="utf-8" />
				<meta name="viewport" content="width=device-width, initial-scale=1" />
				<link rel="icon" href="data:," />
				<title>"Plumb"</title>
				<HydrationScripts options />
				<style>{include_str!("../../assets/app.css")}</style>
			</head>
			<body>
				<App />
			</body>
		</html>
	}
}

/// Hydrates server markup when the document's hydration script calls it.
#[cfg(all(target_arch = "wasm32", feature = "hydrate"))]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn hydrate() {
	#[cfg(feature = "devtools")]
	leptoskit::devtools::install(env!("CARGO_PKG_NAME"));
	// The browser's sign-in client talks to the page's own origin, and
	// configures the RPC client and live socket too.
	leptos::mount::hydrate_body(|| {
		leptoskit::auth::client::configure(leptoskit::auth::client::ClientConfig::new());
		App()
	});
}

/// Mounts the CSR application when the browser loads its Wasm module.
#[cfg(all(
	target_arch = "wasm32",
	feature = "web",
	not(feature = "hydrate"),
	not(feature = "extension")
))]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn start() {
	#[cfg(feature = "devtools")]
	leptoskit::devtools::install(env!("CARGO_PKG_NAME"));
	leptos::mount::mount_to_body(|| {
		leptoskit::auth::client::configure(leptoskit::auth::client::ClientConfig::new());
		App()
	});
}

/// The native guest's executor for requests the query client starts itself.
#[cfg(any(test, all(target_arch = "wasm32", feature = "native")))]
mod tasks;

/// Mounts the same application in the native Wasm runtime.
#[cfg(all(target_arch = "wasm32", feature = "native"))]
#[unsafe(no_mangle)]
pub extern "C" fn leptoskit_main() {
	tasks::start();
	// A native app has to be told where its server is.
	leptoskit::auth::client::configure(leptoskit::auth::client::ClientConfig::new().origin(SERVER));
	let navigation = routes::Navigation::new(routes::Route::Home);
	navigation.bind_system_back();
	let initialized = std::cell::Cell::new(false);
	leptoskit::guest::mount(move || {
		// The guest owner also holds the SDK's remembered screen state.
		if !initialized.replace(true) {
			provide();
		}
		navigation.render()
	});
	tasks::poll();
}

/// Android system Back and similar host signals: 1 when the router popped a
/// route, 0 when the host should leave the app.
#[cfg(all(target_arch = "wasm32", feature = "native"))]
#[unsafe(no_mangle)]
pub extern "C" fn leptoskit_system_back() -> i32 {
	match leptoskit_router::dispatch_system_back() {
		leptoskit_router::SystemBack::Consumed => 1,
		leptoskit_router::SystemBack::Propagate => 0,
	}
}

/// Forwards platform-neutral events to the shared tree's handlers, then runs
/// the tasks they started.
#[cfg(all(target_arch = "wasm32", feature = "native"))]
#[unsafe(no_mangle)]
pub extern "C" fn leptoskit_event(node: i64, kind: i32, ptr: i32, len: i32) -> i32 {
	let handled = leptoskit::guest::dispatch(node, kind, ptr, len);
	tasks::poll();
	handled
}

/// Settles the values application state bound, after a turn.
#[cfg(all(target_arch = "wasm32", feature = "native"))]
#[unsafe(no_mangle)]
pub extern "C" fn leptoskit_flush() {
	leptoskit::guest::flush();
}

/// Runs the tasks a plugin reply woke, such as a sign-in request's answer.
#[cfg(all(target_arch = "wasm32", feature = "native"))]
#[unsafe(no_mangle)]
pub extern "C" fn leptoskit_poll() {
	tasks::poll();
}

/// Allocates the native runtime's event payload buffer.
#[cfg(all(target_arch = "wasm32", feature = "native"))]
#[unsafe(no_mangle)]
pub extern "C" fn leptoskit_alloc(len: i32) -> i32 {
	leptoskit::guest::alloc(len)
}

/// Reports the native UI bridge ABI implemented by this app.
#[cfg(all(target_arch = "wasm32", feature = "native"))]
#[unsafe(no_mangle)]
pub extern "C" fn leptoskit_abi_version() -> i32 {
	leptoskit::guest::ABI_VERSION as i32
}

// The browser extension's popup and background worker; see `extension.rs`.
#[cfg(feature = "extension")]
leptoskit::extension::entry!(main: extension::main, background: extension::background);
