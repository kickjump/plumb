//! Web SSR entrypoint. Application UI and backend handlers live in their
//! crates.
//!
//! Axum, Tokio and the SSR route adapter come from `leptoskit::server`.

mod atlas;
mod sign_in;

use std::net::SocketAddr;
use std::num::NonZeroU16;

use leptoskit::rpc::server::Roles;
use leptoskit::server::GracefulShutdown;
use leptoskit::server::LeptoskitRoutes as _;
use leptoskit::server::Readiness;
use leptoskit::server::tokio;
use leptoskit::web::ShellOptions;
use leptoskit::web::SsrOptions;
use plumb_app::routes;
use plumb_app::shell;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
	// Release verification reads this executable's checkpoint without starting
	// the application. No database URL, sign-in keys, or port is needed.
	if leptoskit::db::export_migration_contract_if_requested(
		plumb_db::MIGRATIONS,
		plumb_db::MIGRATION_SCHEMA,
	)? {
		return Ok(());
	}

	// `leptoskit rpc spec` and `leptoskit rpc generate` run this binary with
	// `LEPTOSKIT_RPC_SPEC_OUT` set to read the published API: this writes it
	// there and exits, before anything below reads configuration, opens the
	// database, loads the sign-in keys or binds a port. Otherwise it checks
	// that no two operations share a route.
	leptoskit::rpc::spec::export_if_requested();

	let mut shell_options = ShellOptions::from_env();
	if std::env::var_os("LEPTOSKIT_OUTPUT_NAME").is_none()
		&& std::env::var_os("LEPTOS_OUTPUT_NAME").is_none()
	{
		shell_options.output_name = "plumb_app".into();
	}

	let site_root = std::env::var("LEPTOSKIT_SITE_ROOT")
		.or_else(|_| std::env::var("LEPTOS_SITE_ROOT"))
		.unwrap_or_else(|_| "dist".to_owned());
	let address = listen_address(
		std::env::var_os("PORT").as_deref(),
		std::env::var_os("LEPTOSKIT_SITE_ADDR")
			.or_else(|| std::env::var_os("LEPTOS_SITE_ADDR"))
			.as_deref(),
	)?;
	let config = sign_in::config(address)?;

	// `--role` (or `LEPTOSKIT_ROLE`) picks which parts of the app this
	// process runs, every one unless it says: `web` serves the pages, the
	// API and sign-in, and `live` the live sockets. `worker` runs Atlas
	// ingestion and `capture` is reserved for replication capture.
	let roles = Roles::from_env_and_args()?;
	let package_dir = format!("{site_root}/{}", shell_options.site_pkg_dir);
	let assets_dir = format!("{site_root}/assets");
	let ssr = SsrOptions::new(shell_options);
	// `/readyz` answers 200 once every check passes, so a load balancer only
	// sends traffic to an instance that can serve it. It checks only what
	// this process runs.
	let readiness = Readiness::new();
	let migrated = readiness.check("migrations");
	let live_ready = roles.live().then(|| readiness.check("live"));
	// The database, migrated before the first request.
	let url = std::env::var("DATABASE_URL").unwrap_or_else(|_| "sqlite://plumb.sqlite3".to_owned());

	let db = leptoskit::db::Db::connect(&url).await?;

	for name in db
		.migrate_startup(plumb_db::MIGRATIONS, plumb_db::MIGRATION_SCHEMA)
		.await?
	{
		println!("applied migration {name}");
	}

	plumb_backend::publish_bundled_cases(&db).await?;

	migrated.pass();

	// Sign-in, from `[auth]` in leptoskit.toml. Each new account gets a
	// `User` row.
	let auth = sign_in::service::<plumb_db::User>(&db, &config)?;

	// The queries and mutations in plumb_backend, each run as whoever
	// signed in, so the tables' policies apply: `POST {path}/<name>`
	// (`/rpc` by default, with the JSON routes also kept on `/api`), and the
	// live socket at `[rpc].live_path`, or `{path}/live`, where a screen or
	// a generated client subscribes to a query and receives every change to
	// its result. Once `[auth] origin` names the site, the socket refuses
	// pages from anywhere else; native apps, which send no `Origin`, sign in
	// with a token.
	let operations = plumb_backend::operations(db.clone())
		.rpc_config(&config.rpc)
		.identify(auth.clone());

	let live = match auth.origin() {
		Some(origin) => operations.live().origin(origin),
		None => operations.live(),
	};

	if let Some(ready) = live_ready {
		live.start().await?;
		ready.pass();
	}

	let routes = leptoskit_router::ssr::route_listings(routes::axum_route_list());
	// The pages, the API and sign-in, with the `web` role. The built files
	// are served with their precompressed brotli and gzip copies when the
	// browser accepts them.
	let mut app = if roles.web() {
		plumb_backend::router(&operations)
			.merge(auth.router())
			// The native apps' association files, for their passkeys.
			.merge(leptoskit::server::app_associations(&config.native))
			.nest_service(
				"/pkg",
				leptoskit::server::static_files(package_dir.as_ref()),
			)
			.nest_service(
				"/assets",
				leptoskit::server::static_files(assets_dir.as_ref()),
			)
			.leptoskit_routes(ssr.clone(), ["/studio"], plumb_app::studio_shell)
			.leptoskit_routes(ssr, routes, shell)
	} else {
		leptoskit::server::axum::Router::new()
	};

	if roles.live() {
		app = app.merge(live.router());
	}

	// The sign-in layer wraps every route above: it finds each request's
	// session and gives handlers a database that acts for whoever is signed
	// in. `/healthz` and `/readyz` join after it, so a probe never needs a
	// session.
	// Atlas identifies service callers itself and never receives the app's
	// session or request-scoped database.
	let atlas = atlas::prepare(&url, &operations, roles, auth.origin())
		.await
		.map_err(|error| format!("Atlas startup failed: {error}"))?;
	let app = app
		.layer(auth.layer())
		.merge(atlas.router)
		.merge(readiness.routes());
	let listener = tokio::net::TcpListener::bind(address).await?;
	let jobs = atlas.jobs.map(|jobs| jobs.start());

	println!("listening on http://{address}");
	// Serves until Ctrl-C or the SIGTERM a container runtime sends. Then
	// `/readyz` fails, every live socket is told to reconnect elsewhere (with
	// jitter, so they don't all come back at once), and after a few seconds
	// for the load balancer to notice, the server stops accepting and
	// finishes the requests in flight.
	let draining = live.clone();
	let (stop, stopped) = tokio::sync::oneshot::channel();
	let shutdown = GracefulShutdown::new()
		.readiness(&readiness)
		.signal(async move {
			leptoskit::server::shutdown_signal().await;
			draining.drain();
			if let Some(live) = atlas.live {
				live.drain();
			}
			let _ = stop.send(());
		});
	// Stop claiming jobs as soon as draining starts. An early serve error
	// also drops the sender, so workers are joined on both paths.
	let (served, ()) = tokio::join!(
		leptoskit::server::serve_listener_with(listener, app, shutdown),
		async move {
			let _ = stopped.await;
			if let Some(jobs) = jobs {
				jobs.shutdown().await;
			}
		}
	);
	served?;

	Ok(())
}

fn listen_address(
	port: Option<&std::ffi::OsStr>,
	site: Option<&std::ffi::OsStr>,
) -> Result<SocketAddr, &'static str> {
	// Cloud terminates TLS upstream and supplies the container port.
	if let Some(port) = port {
		let port = port
			.to_str()
			.and_then(|s| s.parse::<NonZeroU16>().ok())
			.ok_or("PORT must be an integer between 1 and 65535")?;
		return Ok(SocketAddr::from(([0, 0, 0, 0], port.get())));
	}
	match site {
		Some(site) => {
			site.to_str()
				.and_then(|s| s.parse().ok())
				.ok_or("invalid site address")
		}
		None => Ok(SocketAddr::from(([127, 0, 0, 1], 3000))),
	}
}

#[cfg(test)]
mod tests {
	use leptoskit::auth::Auth;
	use leptoskit::auth::Keys;
	use leptoskit::auth::Mailbox;
	use leptoskit::server::axum::body::Body;
	use leptoskit::server::axum::body::to_bytes;
	use leptoskit::server::axum::http::Request;
	use leptoskit::server::tower::ServiceExt;

	use super::*;

	#[test]
	fn cloud_port_overrides_the_site_address_and_rejects_invalid_ports() {
		let local = Some("127.0.0.1:4000".as_ref());
		assert_eq!(
			listen_address(None, None).unwrap().to_string(),
			"127.0.0.1:3000"
		);
		assert_eq!(
			listen_address(None, local).unwrap().to_string(),
			"127.0.0.1:4000"
		);
		assert_eq!(
			listen_address(Some("8080".as_ref()), local)
				.unwrap()
				.to_string(),
			"0.0.0.0:8080"
		);
		for invalid in ["", "0", "65536", "-1", "8080 "] {
			assert!(listen_address(Some(invalid.as_ref()), local).is_err());
		}
	}

	#[tokio::test]
	async fn ssr_renders_the_requested_screen_with_the_globe_and_hydration_loader() {
		let db = leptoskit::db::Db::connect("sqlite::memory:").await.unwrap();
		db.migrate(plumb_db::MIGRATIONS).await.unwrap();
		plumb_backend::publish_bundled_cases(&db).await.unwrap();
		let auth = Auth::builder(&db, Keys::single("test", [9; 32]))
			.mailer(Mailbox::new())
			.origin("https://plumb.example")
			.build()
			.unwrap();
		let operations = plumb_backend::operations(db).identify(auth.clone());
		let app = plumb_backend::router(&operations)
			.merge(auth.router())
			.leptoskit_routes(
				SsrOptions::new(ShellOptions::new("plumb_app")),
				["/studio"],
				plumb_app::studio_shell,
			)
			.leptoskit_routes(
				SsrOptions::new(ShellOptions::new("plumb_app")),
				leptoskit_router::ssr::route_listings(routes::axum_route_list()),
				shell,
			)
			.layer(auth.layer());
		for (path, marker) in [
			("/", "Starship Flight 15"),
			("/studio", "Concorde"),
			("/case?slug=starship-flight-15", "Other explanations"),
			("/sign-in", "Sign in"),
		] {
			let response = app
				.clone()
				.oneshot(Request::get(path).body(Body::empty()).unwrap())
				.await
				.unwrap();
			assert_eq!(response.status(), 200);
			let body = to_bytes(response.into_body(), 8 * 1024 * 1024)
				.await
				.unwrap();
			let html = std::str::from_utf8(&body).unwrap();
			assert!(
				!html.contains("Offline. This case is bundled with Plumb."),
				"{path} fell back to a bundled case"
			);
			if path == "/studio" {
				for expected in [
					"id=\"studio-root\"",
					"/pkg/plumb_app.js",
					"/assets/studio.css",
					"<plumb-orbit",
					marker,
				] {
					assert!(html.contains(expected), "{path} missing {expected}");
				}
				continue;
			}
			for expected in [
				"<title>Plumb</title>",
				"data-lk-appearance=\"light\"",
				"/pkg/plumb_app.js",
				"<canvas",
				"id=\"plumb-globe\"",
				"id=\"plumb-layout\"",
				marker,
			] {
				assert!(html.contains(expected), "{path} missing {expected}");
			}
		}
	}
}
