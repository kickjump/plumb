//! Standalone binary for the Plumb atlas `LeptosKit` service.
//!
//! Opens and migrates the service's own SQLite database, seeds the built-in
//! open-data source catalogue, starts the background ingestion job workers, and
//! serves the typed operations, live queries, stored tile routes, and
//! pull-through NASA GIBS imagery cache under `/_leptoskit/services/atlas`.

use leptoskit_axum::axum::Router;
use leptoskit_axum::service::ServiceEnv;
use leptoskit_db::Db;
use leptoskit_db::PoolOptions;
use leptoskit_rpc::server::Jobs;
use plumb_atlas::MIGRATIONS;
use plumb_atlas::SERVICE;
use plumb_atlas::ingest::AtlasRuntime;
use plumb_atlas::ingest::seed_builtin_sources;

leptoskit_axum::service::main!(plumb_atlas, run);

type Error = Box<dyn std::error::Error + Send + Sync>;

async fn run(env: ServiceEnv) -> Result<Router, Error> {
	env.expect_name(SERVICE)?;
	let url = env
		.database_url()
		.ok_or("the atlas service needs a database: set `database = true`")?;

	let db = match env.database_pool() {
		Some(max_connections) => Db::connect_with(url, PoolOptions { max_connections }).await?,
		None => Db::connect(url).await?,
	};

	for name in db.migrate(MIGRATIONS).await? {
		println!("applied atlas migration {name}");
	}

	seed_builtin_sources(&db).await?;
	let runtime = AtlasRuntime::new_default()?;

	let (router, live) = plumb_atlas::routes(db.clone(), env.public_origin(), runtime.clone());
	live.start().await?;

	// Keep background ingestion workers alive for the service's lifetime.
	let jobs = Jobs::new(db)
		.service(Some(SERVICE))
		.workers(2)
		.queue("ingest", 2)
		.state(runtime)
		.start();
	std::mem::forget(jobs);

	Ok(router)
}
