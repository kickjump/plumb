//! Atlas shares the HTTP listener with Plumb, but owns its SQLite file,
//! caller identification, live feed and ingestion queue.

use std::env;
use std::path::Path;
use std::path::PathBuf;

use leptoskit::db::Db;
use leptoskit::rpc::server::Jobs;
use leptoskit::rpc::server::Live;
use leptoskit::rpc::server::Roles;
use leptoskit::rpc::server::Server;
use leptoskit::server::axum::Router;
use plumb_atlas::ingest::AtlasRuntime;
use plumb_atlas::ingest::seed_builtin_sources;

type Error = Box<dyn std::error::Error>;

#[derive(Default)]
pub(super) struct Atlas {
	pub router: Router,
	pub live: Option<Live>,
	pub jobs: Option<Jobs>,
}

pub(super) async fn prepare(
	app_url: &str,
	app: &Server,
	roles: Roles,
	auth_origin: Option<&str>,
) -> Result<Atlas, Error> {
	if !(roles.web() || roles.live() || roles.worker()) {
		return Ok(Atlas::default());
	}

	let directory = env::var_os("PLUMB_ATLAS_DIR")
		.filter(|value| !value.is_empty())
		.map_or_else(|| default_directory(app_url).to_owned(), PathBuf::from);
	let cache = env::var_os("PLUMB_ATLAS_CACHE")
		.filter(|value| !value.is_empty())
		.map_or_else(|| directory.join("atlas-cache"), PathBuf::from);
	let public_origin = match env::var(leptoskit::service::PUBLIC_ORIGIN_ENV) {
		Ok(value) => Some(value),
		Err(env::VarError::NotPresent) => None,
		Err(env::VarError::NotUnicode(_)) => {
			return Err("LEPTOSKIT_PUBLIC_ORIGIN must be UTF-8".into());
		}
	};
	let origin = public_origin
		.as_deref()
		.map(str::trim)
		.filter(|s| !s.is_empty())
		.or(auth_origin);

	open(app_url, app, roles, origin, &directory, cache).await
}

fn sqlite_path(url: &str) -> Option<&Path> {
	url.strip_prefix("sqlite://")
		.or_else(|| url.strip_prefix("sqlite:"))
		.filter(|path| *path != ":memory:")
		.map(Path::new)
}

fn default_directory(app_url: &str) -> &'static Path {
	// Cloud mounts /data for its sqlite:///data/app.db replica.
	if sqlite_path(app_url).and_then(Path::parent) == Some(Path::new("/data")) {
		Path::new("/data")
	} else {
		Path::new(".leptoskit/services/atlas")
	}
}

async fn open(
	app_url: &str,
	app: &Server,
	roles: Roles,
	origin: Option<&str>,
	directory: &Path,
	cache: PathBuf,
) -> Result<Atlas, Error> {
	let path = directory.join("atlas.sqlite3");
	// The app is already open. Check aliases (including hard links) before
	// opening a second pool or running any Atlas migrations.
	if let Some(app_path) = sqlite_path(app_url)
		&& path.try_exists()?
		&& same_file::is_same_file(app_path, &path)?
	{
		return Err("Atlas and Plumb require separate SQLite files".into());
	}

	std::fs::create_dir_all(directory)
		.map_err(|error| format!("creating database directory: {error}"))?;
	// An existing directory can still be on a read-only mount.
	std::fs::create_dir_all(&cache)
		.and_then(|()| tempfile::tempfile_in(&cache))
		.map_err(|error| format!("checking writable Atlas cache: {error}"))?;
	let runtime = AtlasRuntime::with_cache_dir(cache)?;
	let filename = path.to_str().ok_or("Atlas database path must be UTF-8")?;
	let db = Db::connect(&format!("sqlite://{filename}")).await?;
	// The SDK's schema inventory includes both crates. Apply only the
	// service's embedded history, independently of the app's release window.
	for name in db.migrate(plumb_atlas::MIGRATIONS).await? {
		println!("applied atlas migration {name}");
	}
	seed_builtin_sources(&db).await?;

	let (router, live) = plumb_atlas::routes(db.clone(), origin, runtime.clone(), roles);
	// Server::router installs its server globally for in-process SSR calls.
	app.install();
	if roles.live() {
		live.start().await?;
	}

	Ok(Atlas {
		router,
		live: roles.live().then_some(live),
		jobs: roles.worker().then(|| plumb_atlas::jobs(db, runtime)),
	})
}

#[cfg(test)]
mod tests {
	use leptoskit::db::Read;
	use leptoskit::db::Statement;
	use leptoskit::db::Value;
	use leptoskit::rpc;
	use leptoskit::server::axum::body::Body;
	use leptoskit::server::axum::body::to_bytes;
	use leptoskit::server::axum::http::Request;
	use leptoskit::server::axum::http::StatusCode;
	use leptoskit::server::axum::response::Response;
	use leptoskit::server::tokio;
	use leptoskit::server::tower::ServiceExt;
	use plumb_backend::rpc::cases::ListPublicCases;

	use super::*;

	const PREFIX: &str = "/_leptoskit/services/atlas";

	#[test]
	fn storage_matches_local_cli_and_cloud_volume() {
		assert_eq!(
			default_directory("sqlite://plumb.sqlite3").join("atlas.sqlite3"),
			Path::new(".leptoskit/services/atlas/atlas.sqlite3")
		);
		assert_eq!(
			default_directory("sqlite:///data/app.db").join("atlas.sqlite3"),
			Path::new("/data/atlas.sqlite3")
		);
	}

	#[tokio::test]
	async fn rejects_shared_file_and_unusable_cache_before_migrating() -> Result<(), Error> {
		let dir = tempfile::tempdir()?;
		let file = dir.path().join("app.db");
		let url = format!("sqlite://{}", file.display());
		let app = plumb_backend::operations(Db::connect(&url).await?);
		let atlas = dir.path().join("atlas.sqlite3");
		std::fs::hard_link(&file, &atlas)?;
		let cache = dir.path().join("cache");
		assert!(
			open(&url, &app, Roles::ALL, None, dir.path(), cache.clone())
				.await
				.is_err()
		);
		assert!(app.db().applied_migrations().await?.is_empty());
		std::fs::remove_file(&atlas)?;
		std::fs::write(&cache, b"file")?;
		assert!(
			open(&url, &app, Roles::ALL, None, dir.path(), cache)
				.await
				.is_err()
		);
		assert!(!atlas.exists());
		Ok(())
	}

	async fn post(router: &Router, path: &str) -> Response {
		let request = Request::post(path)
			.header("content-type", "application/json")
			.body(Body::from("{}"))
			.unwrap();
		router.clone().oneshot(request).await.unwrap()
	}

	async fn assert_schema(db: &Db, expected: &str) -> Result<(), Error> {
		let tables = db
			.fetch(Statement {
				sql: "SELECT name FROM sqlite_schema WHERE name IN ('users', 'atlas_sources')"
					.into(),
				args: vec![],
			})
			.await?;
		assert_eq!(tables, vec![vec![Value::Text(expected.into())]]);
		Ok(())
	}

	#[tokio::test]
	async fn one_listener_keeps_databases_and_operations_separate() -> Result<(), Error> {
		let dir = tempfile::tempdir()?;
		let url = format!("sqlite://{}", dir.path().join("plumb.sqlite3").display());
		let db = Db::connect(&url).await?;
		db.migrate(plumb_db::MIGRATIONS).await?;
		let app = plumb_backend::operations(db);
		let router = app.router();
		let cache = dir.path().join("cache");
		let atlas = open(
			&url,
			&app,
			Roles::ALL,
			Some("https://app.test"),
			dir.path(),
			cache.clone(),
		)
		.await?;
		assert!(cache.is_dir());
		let live = atlas.live.expect("live role");
		assert!(live.is_started());
		let jobs = atlas.jobs.expect("worker role").start();
		let router = router.merge(atlas.router);

		// An SSR call must still use the app server after constructing Atlas.
		let page = rpc::client::call(ListPublicCases {
			page: Default::default(),
		})
		.await?;
		assert!(page.items.is_empty());
		let sources = post(&router, &format!("{PREFIX}/rpc/list_sources")).await;
		assert_eq!(sources.status(), StatusCode::OK);
		let body = to_bytes(sources.into_body(), 1024 * 1024).await?;
		assert!(std::str::from_utf8(&body)?.contains("nasa-gibs"));
		for path in [
			"/rpc/list_sources".to_owned(),
			format!("{PREFIX}/rpc/list_public_cases"),
			format!("{PREFIX}/rpc/register_source"),
			format!("{PREFIX}/rpc/ingest_terrain_job"),
			format!("{PREFIX}/api/ingest_osm_history_job"),
		] {
			assert_eq!(
				post(&router, &path).await.status(),
				StatusCode::NOT_FOUND,
				"{path}"
			);
		}
		let request = Request::get(format!("{PREFIX}/live/events"))
			.header("origin", "https://elsewhere.test")
			.body(Body::empty())?;
		assert_eq!(
			router.oneshot(request).await?.status(),
			StatusCode::FORBIDDEN
		);
		live.drain();
		jobs.shutdown().await;

		let path = dir.path().join("atlas.sqlite3");
		assert!(path.is_file());
		let reopened = Db::connect(&format!("sqlite://{}", path.display())).await?;
		assert_schema(&reopened, "atlas_sources").await?;
		assert_schema(app.db(), "users").await?;
		assert!(reopened.migrate(plumb_atlas::MIGRATIONS).await?.is_empty());
		Ok(())
	}

	#[test]
	fn ingestion_is_only_registered_for_atlas_workers() {
		let service = Some(plumb_atlas::SERVICE);
		for name in ["ingest_osm_history_job", "ingest_terrain_job"] {
			assert!(rpc::job_registration_in(service, name).is_some());
			assert!(rpc::job_registration(name).is_none());
		}
		for op in rpc::server::registrations_in(service).unwrap() {
			assert!(
				op.is_builtin() || matches!(op.kind, rpc::Kind::Query | rpc::Kind::Job),
				"{}",
				op.name
			);
		}
	}
}
