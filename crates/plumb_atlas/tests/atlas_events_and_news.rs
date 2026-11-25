//! Offline integration and unit tests for Plumb atlas world events and news
//! coverage.
//!
//! Uses only small recorded text fixtures served over loopback HTTP — zero
//! external network requests and zero secrets.

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
use std::time::Duration;

use chrono::DateTime;
use chrono::Utc;
use leptoskit_axum::axum::Router;
use leptoskit_axum::axum::extract::Query;
use leptoskit_axum::axum::extract::State;
use leptoskit_axum::axum::http::StatusCode;
use leptoskit_axum::axum::http::header;
use leptoskit_axum::axum::response::IntoResponse;
use leptoskit_axum::axum::routing::get;
use leptoskit_db::Db;
use leptoskit_db::Read;
use leptoskit_db::Statement;
use leptoskit_rpc as rpc;
use plumb_atlas::MIGRATIONS;
use plumb_atlas::context_ingest::ContextRuntime;
use plumb_atlas::context_ingest::evaluate_news_coverage;
use plumb_atlas::context_ingest::ingest_events_window;
use plumb_atlas::context_ingest::ingest_news_window;
use plumb_atlas::context_ops::EventCountsByDay;
use plumb_atlas::context_ops::EventsNearby;
use plumb_atlas::context_ops::NewsSummary as NewsSummaryOp;
use plumb_atlas::eonet::SOURCE_NASA_EONET;
use plumb_atlas::events::CoverageStatus;
use plumb_atlas::events::EventKind;
use plumb_atlas::events::EventTimeline;
use plumb_atlas::events::EventsPage;
use plumb_atlas::events::NewsCursor;
use plumb_atlas::events::NewsItemRecord;
use plumb_atlas::events::NewsPage;
use plumb_atlas::events::NewsSummary;
use plumb_atlas::events::are_near_copies;
use plumb_atlas::events::cluster_near_copies;
use plumb_atlas::events::normalize_news_title_for_publisher;
use plumb_atlas::gdelt::SOURCE_GDELT_DOC;
use plumb_atlas::http_client::HttpClientConfig;
use plumb_atlas::http_client::PoliteHttpClient;
use plumb_atlas::ingest::AtlasRuntime;
use plumb_atlas::ingest::seed_builtin_sources;
use plumb_atlas::schema::AtlasCoverage;
use plumb_atlas::schema::AtlasEvent;
use plumb_atlas::schema::AtlasNewsItem;
use plumb_atlas::schema::AtlasSource;
use plumb_atlas::types::SourceRecord;
use plumb_atlas::usgs::SOURCE_USGS_EARTHQUAKES;
use plumb_atlas::wikipedia::SOURCE_WIKIPEDIA_CURRENT_EVENTS;
use rpc::server::Anonymous;
use rpc::server::ServiceCallers;
use serde::Deserialize;
use serde_json::Value;
use serde_json::json;

const USGS_FIXTURE: &str = include_str!("fixtures/usgs_earthquakes_oct2023.json");
const EONET_FIXTURE: &str = include_str!("fixtures/eonet_events_oct2023.json");
const WIKI_PORTAL_FIXTURE: &str = include_str!("fixtures/wikipedia_portal_oct2023.json");
const WIKI_COORDS_FIXTURE: &str = include_str!("fixtures/wikipedia_coords_oct2023.json");
const GDELT_FIXTURE: &str = include_str!("fixtures/gdelt_starship_nov2026.json");
const PREFIX: &str = "/_leptoskit/services/atlas";

fn ts(iso: &str) -> DateTime<Utc> {
	DateTime::parse_from_rfc3339(iso)
		.expect("valid RFC 3339")
		.with_timezone(&Utc)
}

async fn test_db() -> Db {
	let db = leptoskit_db::testing::sqlite_migrated(MIGRATIONS).await;
	seed_builtin_sources(&db)
		.await
		.expect("builtin sources seed");
	db
}

fn test_http(cache_dir: &std::path::Path) -> PoliteHttpClient {
	PoliteHttpClient::new(HttpClientConfig {
		cache_dir: cache_dir.to_path_buf(),
		max_concurrent_per_host: 2,
		max_attempts: 3,
		base_backoff: Duration::from_millis(5),
		max_backoff: Duration::from_millis(25),
		request_timeout: Duration::from_secs(10),
	})
	.expect("polite HTTP client")
}

#[derive(Clone)]
#[expect(
	clippy::struct_field_names,
	reason = "mock upstream hit counters use explicit *_hits names for clarity"
)]
struct MockContextUpstream {
	usgs_hits: Arc<AtomicUsize>,
	eonet_hits: Arc<AtomicUsize>,
	wiki_portal_hits: Arc<AtomicUsize>,
	wiki_coords_hits: Arc<AtomicUsize>,
	gdelt_hits: Arc<AtomicUsize>,
}

#[derive(Debug, Deserialize)]
struct WikiParams {
	prop: Option<String>,
	titles: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GdeltParams {
	query: Option<String>,
	startdatetime: String,
	enddatetime: String,
}

fn news_day(offset: i64) -> DateTime<Utc> {
	(Utc::now().date_naive() - chrono::Duration::days(3 - offset))
		.and_time(chrono::NaiveTime::MIN)
		.and_utc()
}

fn news_day_end(offset: i64) -> DateTime<Utc> {
	news_day(offset + 1) - chrono::Duration::seconds(1)
}

fn mock_portal_pages(titles: Option<&str>) -> String {
	let mut payload: Value = serde_json::from_str(WIKI_PORTAL_FIXTURE).unwrap();
	let pages = payload
		.pointer_mut("/query/pages")
		.unwrap()
		.as_array_mut()
		.unwrap();
	for title in titles
		.unwrap_or_default()
		.split('|')
		.map(|title| title.replace('_', " "))
	{
		if !pages.iter().any(|page| page["title"] == title) {
			pages.push(json!({
				"title": title,
				"revisions": [{"slots": {"main": {"content": "{{Current events|content=\n}}"}}}]
			}));
		}
	}
	payload.to_string()
}

fn mock_gdelt_page(params: &GdeltParams) -> (StatusCode, String) {
	let query = params.query.as_deref().unwrap_or_default();
	if query.eq_ignore_ascii_case("nothinghere") {
		return (StatusCode::OK, r#"{"articles":[]}"#.to_owned());
	}
	if query == "SecondFailure"
		&& params
			.startdatetime
			.starts_with(&news_day(1).format("%Y%m%d").to_string())
	{
		return (StatusCode::TOO_MANY_REQUESTS, "test throttle".to_owned());
	}
	let payload: Value = serde_json::from_str(GDELT_FIXTURE).unwrap();
	let day = &params.startdatetime[..8];
	let observed_day = if day == news_day(0).format("%Y%m%d").to_string() {
		"20261113"
	} else {
		"20261114"
	};
	let mut articles: Vec<_> = payload["articles"]
		.as_array()
		.unwrap()
		.iter()
		.filter(|article| {
			article["seendate"]
				.as_str()
				.unwrap()
				.starts_with(observed_day)
		})
		.cloned()
		.collect();
	for article in &mut articles {
		let timestamp = article["seendate"].as_str().unwrap();
		article["seendate"] = json!(format!("{day}{}", &timestamp[8..]));
	}
	if query == "SplitFailure" && !params.enddatetime.ends_with("235959") {
		return (StatusCode::TOO_MANY_REQUESTS, "test throttle".to_owned());
	}
	if matches!(query, "SplitFailure" | "Saturated") {
		articles.resize(250, articles[0].clone());
	}
	(StatusCode::OK, json!({ "articles": articles }).to_string())
}

async fn start_mock_upstream() -> (SocketAddr, MockContextUpstream) {
	let state = MockContextUpstream {
		usgs_hits: Arc::new(AtomicUsize::new(0)),
		eonet_hits: Arc::new(AtomicUsize::new(0)),
		wiki_portal_hits: Arc::new(AtomicUsize::new(0)),
		wiki_coords_hits: Arc::new(AtomicUsize::new(0)),
		gdelt_hits: Arc::new(AtomicUsize::new(0)),
	};

	let router = Router::new()
		.route(
			"/usgs/query",
			get(|State(state): State<MockContextUpstream>| {
				async move {
					state.usgs_hits.fetch_add(1, Ordering::SeqCst);
					(
						StatusCode::OK,
						[(header::CONTENT_TYPE, "application/json")],
						USGS_FIXTURE,
					)
						.into_response()
				}
			}),
		)
		.route(
			"/eonet/events",
			get(|State(state): State<MockContextUpstream>| {
				async move {
					state.eonet_hits.fetch_add(1, Ordering::SeqCst);
					(
						StatusCode::OK,
						[(header::CONTENT_TYPE, "application/json")],
						EONET_FIXTURE,
					)
						.into_response()
				}
			}),
		)
		.route(
			"/wiki/api.php",
			get(
				|State(state): State<MockContextUpstream>, Query(params): Query<WikiParams>| {
					async move {
						if params.prop.as_deref() == Some("coordinates") {
							state.wiki_coords_hits.fetch_add(1, Ordering::SeqCst);
							(
								StatusCode::OK,
								[(header::CONTENT_TYPE, "application/json")],
								WIKI_COORDS_FIXTURE,
							)
								.into_response()
						} else {
							state.wiki_portal_hits.fetch_add(1, Ordering::SeqCst);
							(
								StatusCode::OK,
								[(header::CONTENT_TYPE, "application/json")],
								mock_portal_pages(params.titles.as_deref()),
							)
								.into_response()
						}
					}
				},
			),
		)
		.route(
			"/gdelt/doc",
			get(
				|State(state): State<MockContextUpstream>, Query(params): Query<GdeltParams>| {
					async move {
						state.gdelt_hits.fetch_add(1, Ordering::SeqCst);
						let (status, body) = mock_gdelt_page(&params);
						(status, [(header::CONTENT_TYPE, "application/json")], body).into_response()
					}
				},
			),
		)
		.with_state(state.clone());

	let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
		.await
		.expect("bind mock upstream");
	let addr = listener.local_addr().expect("mock addr");
	tokio::spawn(async move {
		leptoskit_axum::axum::serve(listener, router)
			.await
			.expect("serve mock upstream");
	});
	(addr, state)
}

fn mock_context_runtime(addr: SocketAddr, cache_dir: &std::path::Path) -> ContextRuntime {
	ContextRuntime {
		http: test_http(cache_dir),
		gdelt_url: format!("http://{addr}/gdelt/doc"),
		usgs_url: format!("http://{addr}/usgs/query"),
		eonet_url: format!("http://{addr}/eonet/events"),
		wikipedia_api_url: format!("http://{addr}/wiki/api.php"),
	}
}

async fn start_atlas_http(db: Db, cache_dir: &std::path::Path) -> SocketAddr {
	let atlas_rt = AtlasRuntime {
		http: test_http(cache_dir),
		overpass_url: "http://127.0.0.1:1/unused".to_owned(),
		copernicus_base_url: "http://127.0.0.1:1/unused".to_owned(),
		gibs_base_url: "http://127.0.0.1:1/unused".to_owned(),
	};
	let (router, live) = plumb_atlas::routes_with(
		db,
		Some("http://app.test"),
		atlas_rt,
		ServiceCallers::new(Anonymous),
	);
	live.start().await.expect("live starts");
	let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
		.await
		.expect("bind atlas");
	let addr = listener.local_addr().expect("atlas addr");
	tokio::spawn(async move {
		leptoskit_axum::axum::serve(listener, router)
			.await
			.expect("atlas serves");
	});
	addr
}

async fn rpc_post(addr: SocketAddr, operation: &str, args: Value) -> (u16, String) {
	let resp = reqwest::Client::new()
		.post(format!("http://{addr}{PREFIX}/rpc/{operation}"))
		.json(&args)
		.send()
		.await
		.expect("rpc post succeeds");
	let status = resp.status().as_u16();
	let body = resp.text().await.expect("rpc body");
	(status, body)
}

fn make_news_item(url: &str, title: &str, publisher: &str, seen_iso: &str) -> NewsItemRecord {
	NewsItemRecord {
		source_slug: SOURCE_GDELT_DOC.to_owned(),
		query_key: "starship".to_owned(),
		url: url.to_owned(),
		title: title.to_owned(),
		normalized_title: normalize_news_title_for_publisher(title, Some(publisher)),
		excerpt: None,
		publisher: publisher.to_owned(),
		publisher_country: Some("United States".to_owned()),
		language: Some("English".to_owned()),
		published_at: None,
		first_seen_at: ts(seen_iso),
		mentioned_places: Vec::new(),
		fetched_at: ts("2026-11-25T11:00:00Z"),
	}
}

#[tokio::test]
async fn public_context_router_has_no_collection_or_write_operations() {
	let temp = tempfile::tempdir().unwrap();
	let db = test_db().await;
	let service_addr = start_atlas_http(db.clone(), temp.path()).await;

	for operation in [
		"news_for_query",
		"store_news_batch",
		"check_news_pull_through",
		"enqueue_news_ingest",
		"enqueue_events_ingest",
	] {
		let (status, _) = rpc_post(service_addr, operation, json!({})).await;
		assert_eq!(status, 404, "{operation}");
	}

	assert_eq!(AtlasNewsItem::query().count(&db).await.unwrap(), 0);
	let mut source = plumb_atlas::gdelt::gdelt_source_record();
	source.name = "Untrusted attribution".to_owned();
	for kind in ["news", "vector"] {
		source.kind = kind.to_owned();
		let (status, _) =
			rpc_post(service_addr, "register_source", json!({ "source": source })).await;
		assert!(
			(400..500).contains(&status),
			"registration must reject {kind}"
		);
	}
	for slug in [" GDELT-DOC-2", "gdelt-doc-2 ", " USGS-EARTHQUAKES"] {
		source.slug = slug.to_owned();
		let (status, _) =
			rpc_post(service_addr, "register_source", json!({ "source": source })).await;
		assert!((400..500).contains(&status), "{slug}");
	}
}

#[tokio::test]
async fn normal_startup_and_ingestion_can_be_rolled_back() {
	const EVENTS: &str = "20261125T123041_events_and_news";
	const GROUND: &str = "20261125T191443_add_ground_photos";
	const NO_SCHEMA_ROWS: [Vec<leptoskit_db::Value>; 0] = [];

	let temp = tempfile::tempdir().unwrap();
	let (mock_addr, _) = start_mock_upstream().await;
	let runtime = mock_context_runtime(mock_addr, temp.path());
	let db = test_db().await;
	let ground_schema = ground_photo_schema(&db).await;
	assert_ne!(ground_schema, NO_SCHEMA_ROWS);

	let (from, to) = (news_day(0), news_day_end(0));
	ingest_news_window(&db, &runtime, "Starship", from, to, true)
		.await
		.unwrap();
	let news_count = AtlasNewsItem::query().count(&db).await.unwrap();
	let coverage_count = AtlasCoverage::query().count(&db).await.unwrap();
	assert!(news_count > 0);
	assert!(coverage_count > 0);

	assert_eq!(db.rollback(MIGRATIONS, 1).await.unwrap(), [GROUND]);
	assert_eq!(ground_photo_schema(&db).await, NO_SCHEMA_ROWS);
	assert_eq!(AtlasNewsItem::query().count(&db).await.unwrap(), news_count);
	assert_eq!(
		AtlasCoverage::query().count(&db).await.unwrap(),
		coverage_count
	);

	assert_eq!(db.rollback(MIGRATIONS, 1).await.unwrap(), [EVENTS]);
	let context_tables = db
		.fetch(Statement::new(
			"SELECT name FROM sqlite_schema WHERE type = 'table' AND name IN ('atlas_events', 'atlas_news_items')",
			vec![],
		))
		.await
		.unwrap();
	assert_eq!(context_tables, NO_SCHEMA_ROWS);
	assert_eq!(AtlasCoverage::query().count(&db).await.unwrap(), 0);

	let source_slugs: Vec<_> = AtlasSource::query()
		.order_by(|row| row.slug.asc())
		.all(&db)
		.await
		.unwrap()
		.into_iter()
		.map(|source| source.slug)
		.collect();
	assert_eq!(
		source_slugs,
		[
			"copernicus-glo-30",
			"naip",
			"nasa-gibs",
			"osm-overpass-attic",
			"pdok",
			"sentinel-2"
		]
	);

	assert_eq!(db.migrate(MIGRATIONS).await.unwrap(), [EVENTS, GROUND]);
	assert_eq!(ground_photo_schema(&db).await, ground_schema);
	assert_eq!(AtlasEvent::query().count(&db).await.unwrap(), 0);
	assert_eq!(AtlasNewsItem::query().count(&db).await.unwrap(), 0);
	seed_builtin_sources(&db).await.unwrap();
	ingest_news_window(&db, &runtime, "Starship", from, to, true)
		.await
		.unwrap();
	assert_eq!(AtlasNewsItem::query().count(&db).await.unwrap(), news_count);
	assert_eq!(
		AtlasCoverage::query().count(&db).await.unwrap(),
		coverage_count
	);
}

async fn ground_photo_schema(db: &Db) -> Vec<Vec<leptoskit_db::Value>> {
	db.fetch(Statement::new(
		"SELECT name FROM sqlite_schema WHERE tbl_name GLOB '*atlas_ground_photos*' ORDER BY name",
		vec![],
	))
	.await
	.unwrap()
}

#[tokio::test]
async fn one_local_source_does_not_cover_a_larger_or_combined_query() {
	let temp = tempfile::tempdir().unwrap();
	let (mock_addr, _) = start_mock_upstream().await;
	let runtime = mock_context_runtime(mock_addr, temp.path());
	let db = test_db().await;
	let service_addr = start_atlas_http(db.clone(), temp.path()).await;
	let from = ts("2023-10-05T00:00:00Z");
	let to = ts("2023-10-09T23:59:59Z");
	let area = plumb_atlas::usgs::UsgsRadiusFilter {
		lat: 31.4,
		lon: 34.47,
		radius_km: 10.0,
	};
	plumb_atlas::context_ingest::ingest_usgs_events(&db, &runtime, from, to, None, Some(area))
		.await
		.unwrap();
	for (radius, source) in [(300, Some(SOURCE_USGS_EARTHQUAKES)), (10, None)] {
		let (status, body) = rpc_post(
			service_addr,
			"event_counts_by_day",
			json!({ "from": from, "to": to, "lat": 31.4, "lon": 34.47, "radius_km": radius, "source": source }),
		)
		.await;
		assert_eq!(status, 200, "{body}");
		let result: EventTimeline = serde_json::from_str(&body).unwrap();
		assert_ne!(result.coverage.status, CoverageStatus::Collected);
	}
}

#[test]
fn distinct_long_query_keys_can_store_the_same_url() {
	use plumb_atlas::context_ingest::news_item_key;

	let prefix = "abcdefghij".repeat(10);
	let key = |suffix| {
		news_item_key(
			SOURCE_GDELT_DOC,
			&format!("{prefix} {suffix}"),
			"https://example.test/article",
		)
	};
	assert_ne!(key("first"), key("second"));
}

#[test]
fn reprints_do_not_group_unrelated_generic_titles_or_conflicting_outcomes() {
	let an_item = |url, title, day| make_news_item(url, title, "example.test", day);
	let early = "2026-11-13T00:00:00Z";
	let late = "2026-11-17T00:00:00Z";
	let older = an_item("https://a.test", "Rocket launch delayed", early);
	let newer = an_item("https://b.test", "Rocket launch delayed", late);
	assert_eq!(are_near_copies(&older, &newer), None);

	let launch = an_item(
		"https://a.test",
		"Starship orbital flight test near Boca Chica Texas launches",
		early,
	);
	let explosion = an_item(
		"https://b.test",
		"Starship orbital flight test near Boca Chica Texas explodes",
		early,
	);
	assert_eq!(are_near_copies(&launch, &explosion), None);
	assert_eq!(are_near_copies(&explosion, &launch), None);
}

#[test]
fn eonet_dateline_polygon_stays_at_the_dateline() {
	let body = json!({"events": [{
		"id": "polygon", "title": "Dateline hazard",
		"geometry": [{
			"date": "2023-10-07T00:00:00Z", "type": "Polygon",
			"coordinates": [[[179, 0], [-179, 0], [-179, 2], [179, 2], [179, 0]]]
		}]
	}]});
	let date = ts("2023-10-07T00:00:00Z");
	let parsed =
		plumb_atlas::eonet::parse_eonet_json(body.to_string().as_bytes(), date, date).unwrap();
	let point = parsed[0].location.as_ref().unwrap();
	assert!(point.0.x().abs() > 178.0, "{point:?}");
}

#[test]
fn a_successful_http_error_envelope_is_not_an_empty_collection() {
	let body = br#"{"error":{"code":"maxlag","info":"try again later"}}"#;
	assert!(plumb_atlas::gdelt::parse_gdelt_artlist_json(body).is_err());
	assert!(plumb_atlas::gdelt::parse_gdelt_artlist_json(b"{}").is_err());
	assert!(plumb_atlas::usgs::parse_usgs_geojson(body).is_err());
	let date = ts("2023-10-07T00:00:00Z");
	assert!(plumb_atlas::eonet::parse_eonet_json(body, date, date).is_err());
	assert!(
		plumb_atlas::wikipedia::parse_wikitext_batch_response(body, &[date.date_naive()]).is_err()
	);
	assert!(plumb_atlas::wikipedia::parse_coordinates_batch_response(body).is_err());
}

#[test]
fn near_copy_grouping_merges_reprints_and_keeps_distinct_claims_separate() {
	let items = vec![
		// Exact normalized wire reprint pair (prefix + possessive + trailing outlet).
		make_news_item(
			"https://reuters.com/a",
			"SpaceX's Starship booster explodes after Flight 15 launch in Texas",
			"reuters.com",
			"2026-11-13T16:00:00Z",
		),
		make_news_item(
			"https://yahoo.com/b",
			"UPDATE 1-SpaceX Starship booster explodes after Flight 15 launch in Texas - Reuters",
			"yahoo.com",
			"2026-11-13T16:15:00Z",
		),
		// Trivial wording tweak within 48h -> should join the Flight 15 group.
		make_news_item(
			"https://newstalkzb.co.nz/c",
			"SpaceX Starship booster explodes after Flight 15 launch in South Texas",
			"newstalkzb.co.nz",
			"2026-11-14T08:00:00Z",
		),
		// Different flight number (14 vs 15) -> MUST NOT merge!
		make_news_item(
			"https://space.com/d",
			"SpaceX Starship booster explodes after Flight 14 launch in Texas",
			"space.com",
			"2026-11-14T09:00:00Z",
		),
		// Conflicting outcome polarity (succeeds vs fails) -> MUST NOT merge!
		make_news_item(
			"https://example-a.test/e",
			"SpaceX Starship upper stage heatshield landing test succeeds over Indian Ocean",
			"example-a.test",
			"2026-11-14T11:00:00Z",
		),
		make_news_item(
			"https://example-b.test/f",
			"SpaceX Starship upper stage heatshield landing test fails over Indian Ocean",
			"example-b.test",
			"2026-11-14T11:30:00Z",
		),
		// Trivial wording tweak MORE than 48h later -> MUST NOT merge via fuzzy time window!
		make_news_item(
			"https://late.test/g",
			"SpaceX Starship booster explodes after Flight 15 launch in South Texas",
			"late.test",
			"2026-11-17T00:00:00Z",
		),
	];

	// Pairwise guards verified explicitly.
	assert_eq!(
		are_near_copies(&items[0], &items[1]),
		Some("exact_normalized_title")
	);
	assert_eq!(
		are_near_copies(&items[0], &items[2]),
		Some("near_title_and_time")
	);
	assert_eq!(are_near_copies(&items[0], &items[3]), None);
	assert_eq!(are_near_copies(&items[4], &items[5]), None);
	assert_eq!(are_near_copies(&items[0], &items[6]), None);

	let groups = cluster_near_copies(&items);
	let mut reordered = items.clone();
	reordered.reverse();
	assert_eq!(groups, cluster_near_copies(&reordered));
	assert!(
		groups
			.iter()
			.any(|g| g.item_count == 3 && g.distinct_domains == 3)
	);
	// Flight 14, succeeds, and fails must each remain distinct singletons.
	assert!(
		groups
			.iter()
			.any(|g| g.canonical_title.contains("Flight 14") && g.item_count == 1)
	);
	assert!(
		groups
			.iter()
			.any(|g| g.canonical_title.contains("succeeds") && g.item_count == 1)
	);
	assert!(
		groups
			.iter()
			.any(|g| g.canonical_title.contains("fails") && g.item_count == 1)
	);

	// Explicitly verify >48h prevents fuzzy merge when exact title differs.
	let early = make_news_item(
		"https://early.test/1",
		"SpaceX Starship booster explodes after Flight 15 launch in Texas",
		"early.test",
		"2026-11-13T00:00:00Z",
	);
	let late_tweaked = make_news_item(
		"https://late.test/2",
		"SpaceX Starship booster explodes after Flight 15 launch in South Texas",
		"late.test",
		"2026-11-16T01:00:00Z",
	);
	assert_eq!(are_near_copies(&early, &late_tweaked), None);
	assert_eq!(cluster_near_copies(&[early, late_tweaked]).len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn events_window_boundaries_antimeridian_pagination_and_coverage_honesty() {
	let temp = tempfile::tempdir().expect("tempdir");
	let (mock_addr, mock_state) = start_mock_upstream().await;
	let runtime = mock_context_runtime(mock_addr, temp.path());
	let db = test_db().await;
	let service_addr = start_atlas_http(db.clone(), temp.path()).await;

	let from = ts("2023-10-05T00:00:00Z");
	let to = ts("2023-10-09T23:59:59Z");

	// 1. Before any collection: coverage MUST report `not_collected`.
	let (status, body) = rpc_post(
		service_addr,
		"events_nearby",
		json!({
			"lat": 31.40,
			"lon": 34.47,
			"radius_km": 300.0,
			"from": from,
			"to": to,
		}),
	)
	.await;
	assert_eq!(status, 200, "{body}");
	let before: EventsPage = serde_json::from_str(&body).unwrap();
	assert_eq!(before.items.len(), 0);
	assert_eq!(before.coverage.status, CoverageStatus::NotCollected);
	assert!(before.coverage.note.contains("Nothing has been collected"));

	// 2. Collect all 3 event sources (USGS, EONET, Wikipedia) for 2023-10-05..2023-10-09.
	let summary1 = ingest_events_window(&db, &runtime, from, to, None, None, None)
		.await
		.expect("first events ingest");
	assert_eq!(summary1.steps_executed, 3);
	assert_eq!(summary1.by_source[SOURCE_USGS_EARTHQUAKES], 3);
	assert_eq!(summary1.by_source[SOURCE_NASA_EONET], 4);
	assert!(summary1.by_source[SOURCE_WIKIPEDIA_CURRENT_EVENTS] >= 4);
	let total_rows = AtlasEvent::query().count(&db).await.unwrap();
	assert_eq!(total_rows, summary1.events_written);

	// 3. Idempotent re-collection: row count stays identical and zero extra upstream hits!
	let usgs_hits_1 = mock_state.usgs_hits.load(Ordering::SeqCst);
	let eonet_hits_1 = mock_state.eonet_hits.load(Ordering::SeqCst);
	let wiki_hits_1 = mock_state.wiki_portal_hits.load(Ordering::SeqCst);
	let _summary2 = ingest_events_window(&db, &runtime, from, to, None, None, None)
		.await
		.expect("second idempotent events ingest");
	assert_eq!(AtlasEvent::query().count(&db).await.unwrap(), total_rows);
	assert_eq!(mock_state.usgs_hits.load(Ordering::SeqCst), usgs_hits_1);
	assert_eq!(mock_state.eonet_hits.load(Ordering::SeqCst), eonet_hits_1);
	assert_eq!(
		mock_state.wiki_portal_hits.load(Ordering::SeqCst),
		wiki_hits_1
	);

	// 4. Antimeridian + exact window boundary, empty-collected, partial coverage, pagination, timeline.
	verify_antimeridian_and_coverage_edges(service_addr, from, to).await;
	verify_gaza_area_pagination_and_timeline(service_addr, from, to).await;

	let bbox = json!({"west": -150.0, "south": 0.0, "east": -149.0, "north": 1.0});
	let (status, body) = rpc_post(service_addr, "coverage_for_area", json!({"bbox": bbox})).await;
	assert_eq!(status, 200, "{body}");
	assert_eq!(
		serde_json::from_str::<Value>(&body).unwrap()["entries"],
		json!([])
	);
	let (status, body) =
		rpc_post(service_addr, "attribution_for_area", json!({"bbox": bbox})).await;
	assert_eq!(status, 200, "{body}");
	assert_eq!(serde_json::from_str::<Value>(&body).unwrap(), json!([]));

	let mut runtime = runtime;
	runtime.http = runtime.http.refreshing_gets();
	let refreshed = ingest_events_window(&db, &runtime, from, to, None, None, None)
		.await
		.unwrap();
	assert!(
		refreshed.source_errors.is_empty(),
		"{:?}",
		refreshed.source_errors
	);
	assert_eq!(mock_state.usgs_hits.load(Ordering::SeqCst), usgs_hits_1 + 1);
	assert_eq!(
		mock_state.eonet_hits.load(Ordering::SeqCst),
		eonet_hits_1 + 1
	);
	assert_eq!(
		mock_state.wiki_portal_hits.load(Ordering::SeqCst),
		wiki_hits_1 + 1
	);
}

async fn verify_antimeridian_and_coverage_edges(
	service_addr: SocketAddr,
	from: DateTime<Utc>,
	to: DateTime<Utc>,
) {
	// Query centered at (-18.0, 179.9) with 150 km radius across [2023-10-05T00:00:00Z, 2023-10-09T23:59:59Z].
	// - us_antimeridian_east at (-18.0, 179.6) at exact `from` -> INCLUDED (~31.7 km)
	// - us_antimeridian_west at (-18.0, -179.5) at exact `to` -> INCLUDED across +/-180 deg (~63.5 km)
	// - us_window_after at (-18.0, -179.6) at `to + 1s` -> EXCLUDED by window boundary!
	let (status, body) = rpc_post(
		service_addr,
		"events_nearby",
		json!({
			"lat": -18.0,
			"lon": 179.9,
			"radius_km": 150.0,
			"from": from,
			"to": to,
			"kinds": ["earthquake"],
		}),
	)
	.await;
	assert_eq!(status, 200, "{body}");
	let anti: EventsPage = serde_json::from_str(&body).unwrap();
	assert_eq!(anti.coverage.status, CoverageStatus::Collected);
	assert_eq!(
		anti.items.len(),
		2,
		"expected both sides of antimeridian and not to+1s"
	);
	assert_eq!(anti.items[0].event.source_event_id, "us_antimeridian_east");
	assert_eq!(anti.items[1].event.source_event_id, "us_antimeridian_west");
	assert!(anti.items[0].distance_km < anti.items[1].distance_km);
	assert!(anti.items[1].distance_km < 100.0);

	// "Collected, and nothing happened" (middle of South Pacific, 50 km radius, collected window).
	let (status, body) = rpc_post(
		service_addr,
		"events_nearby",
		json!({
			"lat": -45.0,
			"lon": -120.0,
			"radius_km": 50.0,
			"from": from,
			"to": to,
		}),
	)
	.await;
	assert_eq!(status, 200, "{body}");
	let empty_collected: EventsPage = serde_json::from_str(&body).unwrap();
	assert_eq!(empty_collected.items.len(), 0);
	assert_eq!(empty_collected.coverage.status, CoverageStatus::Collected);

	// Partial coverage: asking for 2023-10-05..2023-10-12 when only Oct 5..9 was collected.
	let (status, body) = rpc_post(
		service_addr,
		"events_nearby",
		json!({
			"lat": 31.40,
			"lon": 34.47,
			"radius_km": 300.0,
			"from": from,
			"to": ts("2023-10-12T23:59:59Z"),
		}),
	)
	.await;
	assert_eq!(status, 200, "{body}");
	let partial: EventsPage = serde_json::from_str(&body).unwrap();
	assert_eq!(partial.coverage.status, CoverageStatus::Partial);
}

async fn verify_gaza_area_pagination_and_timeline(
	service_addr: SocketAddr,
	from: DateTime<Utc>,
	to: DateTime<Utc>,
) {
	// Pagination & mixed sources around 31.40 N, 34.47 E.
	let (status, body) = rpc_post(
		service_addr,
		"events_nearby",
		json!({
			"lat": 31.40,
			"lon": 34.47,
			"radius_km": 300.0,
			"from": from,
			"to": to,
			"limit": 1,
		}),
	)
	.await;
	assert_eq!(status, 200, "{body}");
	let p1: EventsPage = serde_json::from_str(&body).unwrap();
	assert_eq!(p1.items.len(), 1);
	assert!(p1.has_more);
	assert!(p1.next.is_some());

	let (status, body) = rpc_post(
		service_addr,
		"events_nearby",
		json!({
			"lat": 31.40,
			"lon": 34.47,
			"radius_km": 300.0,
			"from": from,
			"to": to,
			"limit": 1,
			"after": p1.next,
		}),
	)
	.await;
	assert_eq!(status, 200, "{body}");
	let p2: EventsPage = serde_json::from_str(&body).unwrap();
	assert_eq!(p2.items.len(), 1);
	for item in &p2.items {
		assert!(
			p1.items
				.iter()
				.all(|prev| prev.event.source_event_id != item.event.source_event_id)
		);
	}

	let (status, body) = rpc_post(
		service_addr,
		"event_counts_by_day",
		json!({
			"from": from,
			"to": to,
			"lat": 31.40,
			"lon": 34.47,
			"radius_km": 300.0,
		}),
	)
	.await;
	assert_eq!(status, 200, "{body}");
	let timeline: EventTimeline = serde_json::from_str(&body).unwrap();
	assert_eq!(timeline.coverage.status, CoverageStatus::Collected);
	assert!(!timeline.counts_by_kind.contains_key("armed_conflict"));
	assert_eq!(timeline.counts_by_kind.get("wildfire").copied(), Some(1));
	assert_eq!(timeline.counts_by_kind.get("protest").copied(), Some(1));
	assert!(
		timeline
			.sources
			.iter()
			.any(|s| s.slug == SOURCE_WIKIPEDIA_CURRENT_EVENTS && s.licence == "CC-BY-SA-4.0")
	);
	assert!(timeline.sources.iter().any(|s| s.slug == SOURCE_NASA_EONET));

	let _ = EventsNearby {
		lat: 31.4,
		lon: 34.47,
		radius_km: 300.0,
		from,
		to,
		kinds: Some(vec![EventKind::ArmedConflict]),
		source: None,
		min_magnitude: None,
		limit: Some(10),
		after: None,
	};
	let _ = EventCountsByDay {
		from,
		to,
		lat: None,
		lon: None,
		radius_km: None,
		kinds: None,
		source: None,
		min_magnitude: None,
	};
}

#[tokio::test(flavor = "multi_thread")]
async fn deliberate_news_collection_leaves_queries_read_only_and_pages_stable() {
	use plumb_atlas::context_ingest::context_revision;
	use plumb_atlas::context_ingest::verify_context_revision;

	let temp = tempfile::tempdir().unwrap();
	let (mock_addr, mock_state) = start_mock_upstream().await;
	let runtime = mock_context_runtime(mock_addr, temp.path());
	let db = test_db().await;
	let service_addr = start_atlas_http(db.clone(), temp.path()).await;
	let from = news_day(0);
	let to = news_day_end(1);
	let summary_args = json!({ "query": "Starship", "from": from, "to": to });

	let (status, body) = rpc_post(service_addr, "news_summary", summary_args.clone()).await;
	assert_eq!(status, 200, "{body}");
	let before: NewsSummary = serde_json::from_str(&body).unwrap();
	assert_eq!(before.raw_item_count, 0);
	assert_eq!(before.coverage.status, CoverageStatus::NotCollected);
	assert_eq!(mock_state.gdelt_hits.load(Ordering::SeqCst), 0);

	let before_publication = context_revision(&db).await.unwrap();
	let collected = ingest_news_window(&db, &runtime, "Starship", from, to, true)
		.await
		.unwrap();
	assert_eq!(collected.items_written, 6);
	assert!(
		verify_context_revision(&db, before_publication)
			.await
			.is_err()
	);
	assert_eq!(mock_state.gdelt_hits.load(Ordering::SeqCst), 2);
	let repeated = ingest_news_window(&db, &runtime, "Starship", from, to, true)
		.await
		.unwrap();
	assert!(repeated.already_covered);
	assert_eq!(mock_state.gdelt_hits.load(Ordering::SeqCst), 2);

	let (status, body) = rpc_post(service_addr, "news_summary", summary_args).await;
	assert_eq!(status, 200, "{body}");
	let summary: NewsSummary = serde_json::from_str(&body).unwrap();
	assert_eq!(summary.coverage.status, CoverageStatus::Collected);
	assert_eq!(summary.raw_item_count, 6);
	assert_eq!(summary.distinct_domain_count, 6);
	assert_eq!(summary.distinct_group_count, 4);
	assert!(summary.grouping_is_heuristic);
	assert!(summary.grouping_caveat.contains("translated reprints"));
	assert!(summary.epistemic_note.contains("GDELT index"));
	assert!(
		summary
			.epistemic_note
			.contains("Publication totals and times are unknown")
	);
	assert_eq!(summary.days.len(), 2);
	assert_eq!(summary.groups[0].item_count, 3);
	assert_eq!(summary.groups[0].distinct_domains, 3);

	let cursor = verify_stored_news_pages(service_addr, &db, from, to).await;
	assert_eq!(mock_state.gdelt_hits.load(Ordering::SeqCst), 2);
	ingest_news_window(&db, &runtime, "Another story", from, to, true)
		.await
		.unwrap();
	let (status, body) = rpc_post(
		service_addr,
		"stored_news_for_query",
		json!({ "query": "Starship", "from": from, "to": to, "after": cursor }),
	)
	.await;
	assert_eq!(status, 400, "{body}");
	assert!(body.contains("Restart from the first page"), "{body}");

	let _ = NewsSummaryOp {
		query: "Starship".to_owned(),
		from,
		to,
	};
	let (status, body) = rpc_post(service_addr, "list_sources", json!({})).await;
	assert_eq!(status, 200, "{body}");
	let sources: Vec<SourceRecord> = serde_json::from_str(&body).unwrap();
	for expected in [
		SOURCE_GDELT_DOC,
		SOURCE_WIKIPEDIA_CURRENT_EVENTS,
		SOURCE_USGS_EARTHQUAKES,
		SOURCE_NASA_EONET,
	] {
		assert!(sources.iter().any(|source| source.slug == expected));
	}
}

async fn verify_stored_news_pages(
	service_addr: SocketAddr,
	db: &Db,
	from: DateTime<Utc>,
	to: DateTime<Utc>,
) -> NewsCursor {
	let (status, body) = rpc_post(
		service_addr,
		"stored_news_for_query",
		json!({ "query": "Starship", "from": from, "to": to, "limit": 3 }),
	)
	.await;
	assert_eq!(status, 200, "{body}");
	let first: NewsPage = serde_json::from_str(&body).unwrap();
	assert!(first.has_more);
	assert!(first.items.iter().all(|item| item.published_at.is_none()));
	let cursor = first.next.expect("first page has a continuation cursor");
	insert_link(db, "https://new.test/after-page-one", to).await;

	let (status, body) = rpc_post(
		service_addr,
		"stored_news_for_query",
		json!({ "query": "  starship  ", "from": from, "to": to, "limit": 3, "after": cursor }),
	)
	.await;
	assert_eq!(status, 200, "{body}");
	let second: NewsPage = serde_json::from_str(&body).unwrap();
	assert_eq!(second.items.len(), 3);
	assert!(!second.has_more);
	assert!(
		first
			.items
			.iter()
			.all(|item| second.items.iter().all(|other| item.url != other.url))
	);
	cursor
}

async fn insert_link(db: &Db, url: &str, first_seen_at: DateTime<Utc>) {
	use plumb_atlas::context_ingest::upsert_news_item;
	use plumb_atlas::events::UpsertNewsItemParams;
	use plumb_atlas::ingest::ensure_builtin_source;

	let source = ensure_builtin_source(db, SOURCE_GDELT_DOC).await.unwrap();
	upsert_news_item(
		db,
		source.id,
		&source.slug,
		"starship",
		UpsertNewsItemParams {
			url: url.to_owned(),
			title: "Another indexed Starship link".to_owned(),
			excerpt: None,
			publisher: "new.test".to_owned(),
			publisher_country: None,
			language: None,
			published_at: None,
			first_seen_at,
			fetched_at: Utc::now(),
			mentioned_places: vec![],
		},
	)
	.await
	.unwrap();
}

#[tokio::test]
async fn gdelt_failed_primary_or_child_slice_and_terminal_caps_never_publish_coverage() {
	for (query, to_offset, error, attempts) in [
		("SecondFailure", 1, "HTTP 429", 2),
		("SplitFailure", 0, "HTTP 429", 2),
		("Saturated", 0, "record limit", 5),
	] {
		let temp = tempfile::tempdir().unwrap();
		let (mock_addr, mock_state) = start_mock_upstream().await;
		let runtime = mock_context_runtime(mock_addr, temp.path());
		let db = test_db().await;
		let from = news_day(0);
		let to = news_day_end(to_offset);

		let result = ingest_news_window(&db, &runtime, query, from, to, true)
			.await
			.unwrap_err();
		assert!(result.contains(error), "{query}: {result}");
		assert_eq!(
			mock_state.gdelt_hits.load(Ordering::SeqCst),
			attempts,
			"{query}"
		);
		assert_eq!(AtlasNewsItem::query().count(&db).await.unwrap(), 0);
		assert_eq!(
			evaluate_news_coverage(&db, query, from, to)
				.await
				.unwrap()
				.status,
			CoverageStatus::NotCollected
		);
	}
}

#[tokio::test]
async fn gdelt_empty_in_range_is_collected_and_force_refetches_it() {
	let temp = tempfile::tempdir().unwrap();
	let (address, state) = start_mock_upstream().await;
	let runtime = mock_context_runtime(address, temp.path());
	let db = test_db().await;

	let old = news_day(-100);
	let error = ingest_news_window(&db, &runtime, "nothinghere", old, old, true)
		.await
		.unwrap_err();
	assert!(error.contains("rolling index window"));
	assert_eq!(
		evaluate_news_coverage(&db, "nothinghere", old, old)
			.await
			.unwrap()
			.status,
		CoverageStatus::NotCollected
	);
	let future = news_day(5);
	assert!(
		ingest_news_window(&db, &runtime, "nothinghere", future, future, true)
			.await
			.is_err()
	);
	assert_eq!(state.gdelt_hits.load(Ordering::SeqCst), 0);

	let day = news_day(0);
	ingest_news_window(&db, &runtime, "nothinghere", day, day, true)
		.await
		.unwrap();
	assert_eq!(
		evaluate_news_coverage(&db, "nothinghere", day, day)
			.await
			.unwrap()
			.status,
		CoverageStatus::Collected
	);
	ingest_news_window(&db, &runtime, "nothinghere", day, day, true)
		.await
		.unwrap();
	assert_eq!(state.gdelt_hits.load(Ordering::SeqCst), 1);
	ingest_news_window(&db, &runtime, "nothinghere", day, day, false)
		.await
		.unwrap();
	assert_eq!(state.gdelt_hits.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn eonet_later_window_preserves_the_earlier_observation() {
	use plumb_atlas::context_ingest::ingest_eonet_events;
	use plumb_atlas::context_ingest::stored_events;

	let temp = tempfile::tempdir().unwrap();
	let (address, _) = start_mock_upstream().await;
	let runtime = mock_context_runtime(address, temp.path());
	let db = test_db().await;
	for from in [ts("2023-10-08T00:00:00Z"), ts("2023-10-09T00:00:00Z")] {
		let to = from + chrono::Duration::seconds(86_399);
		assert_eq!(
			ingest_eonet_events(&db, &runtime, from, to).await.unwrap(),
			1
		);
	}
	let observations = stored_events()
		.order_by(|row| row.occurred_at.asc())
		.all(&db)
		.await
		.unwrap();
	assert_eq!(observations.len(), 2);
	assert_eq!(observations[0].magnitude, Some(35.0));
	assert_eq!(observations[1].magnitude, Some(55.0));
}

#[tokio::test]
async fn redirect_to_a_different_host_never_sends_the_query() {
	use leptoskit_axum::axum::http::HeaderMap;
	use leptoskit_axum::axum::response::Redirect;

	let count = Arc::new(AtomicUsize::new(0));
	let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
	let address = listener.local_addr().unwrap();
	let redirect = format!("http://localhost:{}/target", address.port());
	let router = Router::new()
		.route(
			"/query",
			get(move |headers: HeaderMap| {
				async move {
					assert_eq!(headers[header::USER_AGENT], "map-data-client/1.0");
					Redirect::temporary(&redirect)
				}
			}),
		)
		.route(
			"/target",
			get({
				let count = Arc::clone(&count);
				move || {
					async move {
						count.fetch_add(1, Ordering::SeqCst);
						"should never receive a request"
					}
				}
			}),
		);
	let server =
		tokio::spawn(async move { leptoskit_axum::axum::serve(listener, router).await.unwrap() });
	let temp = tempfile::tempdir().unwrap();
	let http = test_http(temp.path());
	assert!(
		http.get_cached(&format!("http://{address}/query?topic=example"))
			.await
			.is_err()
	);
	assert_eq!(count.load(Ordering::SeqCst), 0);
	server.abort();
}

#[tokio::test]
async fn fractional_usgs_gap_and_magnitude_bound_remain_visible() {
	use plumb_atlas::context_ingest::evaluate_events_coverage;
	use plumb_atlas::context_ingest::ingest_usgs_events;

	let directory = tempfile::tempdir().unwrap();
	let (address, _) = start_mock_upstream().await;
	let runtime = mock_context_runtime(address, directory.path());
	let db = test_db().await;
	let from = ts("2023-10-05T23:59:59Z");
	let after_gap = ts("2023-10-05T23:59:59.500Z");
	let source = Some(SOURCE_USGS_EARTHQUAKES);

	ingest_usgs_events(&db, &runtime, from, from, Some(6.04), None)
		.await
		.unwrap();
	ingest_usgs_events(&db, &runtime, after_gap, after_gap, Some(6.04), None)
		.await
		.unwrap();
	let coverage = evaluate_events_coverage(&db, from, after_gap, None, source, Some(6.04))
		.await
		.unwrap();
	assert_eq!(coverage.status, CoverageStatus::Partial);
	let coverage = evaluate_events_coverage(&db, from, from, None, source, Some(6.0))
		.await
		.unwrap();
	assert_eq!(coverage.status, CoverageStatus::NotCollected);

	let url = plumb_atlas::usgs::build_usgs_query_url(
		&runtime.usgs_url,
		from,
		after_gap,
		Some(6.04),
		None,
		1,
		1,
	)
	.unwrap();
	assert!(url.contains("23%3A59%3A59.500"));
}

#[test]
fn capped_or_unrecognizable_event_responses_have_no_complete_result() {
	let date = ts("2023-10-07T00:00:00Z");
	let payload: Value = serde_json::from_str(EONET_FIXTURE).unwrap();
	let saturated = json!({ "events": vec![payload["events"][0].clone(); 1000] }).to_string();
	assert!(
		plumb_atlas::eonet::parse_eonet_json(saturated.as_bytes(), date, date)
			.unwrap_err()
			.contains("limit")
	);
	let malformed = br#"{"features":[{"properties":{"time":1696636800000}}]}"#;
	assert!(plumb_atlas::usgs::parse_usgs_geojson(malformed).is_err());
	let capped = br#"{"continue":{"cocontinue":"more"},"query":{"pages":[]}}"#;
	assert!(plumb_atlas::wikipedia::parse_coordinates_batch_response(capped).is_err());

	let transclusion = "{{Current events|content=\n{{Other events}}\n}}";
	let events = plumb_atlas::wikipedia::parse_portal_day_wikitext(date.date_naive(), transclusion);
	assert!(!plumb_atlas::wikipedia::recognized_portal_day(
		transclusion,
		&events
	));
	let standard = "{{Current events|content=\n*An election takes place in the capital.\n<!-- All news items above this line -->}}";
	let listed = plumb_atlas::wikipedia::parse_portal_day_wikitext(date.date_naive(), standard);
	assert_eq!(listed.len(), 1);
	assert!(plumb_atlas::wikipedia::recognized_portal_day(
		standard, &listed
	));
}

#[tokio::test]
async fn portal_text_preserves_listing_provenance_and_unambiguous_place_hints() {
	use plumb_atlas::events::EventPointBasis;
	use plumb_atlas::events::EventTimeBasis;
	use plumb_atlas::events::TimePrecision;

	let directory = tempfile::tempdir().unwrap();
	let (address, _) = start_mock_upstream().await;
	let runtime = mock_context_runtime(address, directory.path());
	let db = test_db().await;
	let from = ts("2023-10-07T00:00:00Z");
	let to = ts("2023-10-08T23:59:59Z");
	plumb_atlas::context_ingest::ingest_wikipedia_events(&db, &runtime, from, to)
		.await
		.unwrap();
	let rows = plumb_atlas::context_ingest::stored_events()
		.all(&db)
		.await
		.unwrap();
	let mut ambiguous = 0;
	let mut hinted = 0;
	for row in rows {
		let event = plumb_atlas::context_ingest::event_row_to_record(row).unwrap();
		assert_eq!(event.time_basis, EventTimeBasis::PortalListing);
		assert_eq!(event.time_precision, TimePrecision::Day);
		let attribution = event.attribution.unwrap();
		assert!(attribution.source_page.contains("2023_October_"));
		assert_eq!(
			attribution.licence_url,
			"https://creativecommons.org/licenses/by-sa/4.0/"
		);
		assert!(attribution.changes.contains("shortened text"));
		if event.kind == EventKind::ArmedConflict {
			assert!(event.lat.is_none());
			assert!(event.point_basis.is_none());
			ambiguous += 1;
		} else if event.kind == EventKind::Protest {
			assert_eq!(event.point_basis, Some(EventPointBasis::LinkedArticle));
			assert_eq!(event.place_label.as_deref(), Some("Tel Aviv"));
			hinted += 1;
		}
	}
	assert!(ambiguous > 0);
	assert_eq!(hinted, 1);
}

#[tokio::test]
async fn newsroom_breakdowns_are_bounded_and_domains_are_labeled() {
	use leptoskit_db::Connection;
	use leptoskit_db::Statement;
	use plumb_atlas::events::NEWS_SUMMARY_MAX_ROWS;

	let db = test_db().await;
	let tx = db.begin().await.unwrap();
	tx.execute(Statement::new(
		"WITH RECURSIVE links(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM links WHERE n<2001)
		INSERT INTO atlas_news_items (id, item_key, source_id, source_slug, query_key, url,
			title, normalized_title, publisher, first_seen_at, mentioned_places, fetched_at, created_at, updated_at)
		SELECT randomblob(16), printf('gdelt-doc-2|v2|%06d', n), atlas_sources.id, atlas_sources.slug, 'mixed',
			printf('https://example.test/a/%d', n), printf('Different indexed headline %d', n),
			printf('different indexed headline %d', n), CASE n WHEN 1 THEN 'unknown' ELSE 'example.test' END,
			'2026-11-13T00:00:00.000Z', '[]', '2026-11-14T00:00:00.000Z',
			'2026-11-14T00:00:00.000Z', '2026-11-14T00:00:00.000Z'
		FROM links JOIN atlas_sources ON atlas_sources.slug='gdelt-doc-2'",
		vec![],
	)).await.unwrap();
	tx.commit().await.unwrap();

	let date = ts("2026-11-13T00:00:00Z");
	let summary = plumb_atlas::context_ingest::read_news_summary(&db, "mixed", date, date)
		.await
		.unwrap();
	assert_eq!(summary.raw_item_count, NEWS_SUMMARY_MAX_ROWS + 1);
	assert_eq!(summary.summarized_item_count, NEWS_SUMMARY_MAX_ROWS);
	assert_eq!(summary.distinct_group_count, NEWS_SUMMARY_MAX_ROWS);
	assert_eq!(summary.distinct_domain_count, 1);
	assert_eq!(summary.unknown_domain_items, 1);
}

#[tokio::test]
async fn recorded_only_collection_does_not_open_a_connection_on_a_cache_miss() {
	let directory = tempfile::tempdir().unwrap();
	let (address, state) = start_mock_upstream().await;
	let mut runtime = mock_context_runtime(address, directory.path());
	runtime.http = runtime.http.offline();
	let db = test_db().await;
	let from = news_day(0);
	let to = news_day_end(0);
	let error = ingest_news_window(&db, &runtime, "Starship", from, to, true)
		.await
		.unwrap_err();
	assert!(error.contains("no reusable recorded response"));
	assert_eq!(state.gdelt_hits.load(Ordering::SeqCst), 0);
}

#[test]
fn incomplete_headlines_do_not_create_confident_reprint_matches() {
	let items: Vec<_> = ["", "12345", "Starship launch after twelve prior tests…"]
		.into_iter()
		.flat_map(|title| {
			[
				make_news_item("https://a.test", title, "a.test", "2026-11-13T00:00:00Z"),
				make_news_item("https://b.test", title, "b.test", "2026-11-13T00:00:00Z"),
			]
		})
		.collect();
	assert_eq!(cluster_near_copies(&items).len(), items.len());
}

#[tokio::test]
async fn continuous_event_catalogues_cover_only_the_elapsed_prefix() {
	use chrono::Duration;
	use plumb_atlas::context_ingest::evaluate_events_coverage;

	let db = test_db().await;
	let directory = tempfile::tempdir().unwrap();
	let (address, _) = start_mock_upstream().await;
	let runtime = mock_context_runtime(address, directory.path());
	let from = ts("2023-10-01T00:00:00Z");
	let now = DateTime::from_timestamp_millis(Utc::now().timestamp_millis()).unwrap();
	let tomorrow = now + Duration::days(1);
	let sources = [
		SOURCE_USGS_EARTHQUAKES.to_owned(),
		SOURCE_NASA_EONET.to_owned(),
	];

	let summary = ingest_events_window(&db, &runtime, from, tomorrow, None, None, Some(&sources))
		.await
		.unwrap();
	assert!(
		summary.source_errors.is_empty(),
		"{:?}",
		summary.source_errors
	);

	for source in &sources {
		let coverage = evaluate_events_coverage(&db, from, tomorrow, None, Some(source), None)
			.await
			.unwrap();
		assert_eq!(coverage.status, CoverageStatus::Partial, "{source}");
		let covered_through = coverage.entries[0].time_end.unwrap();
		assert!(covered_through >= now && covered_through <= Utc::now());
		let prefix = evaluate_events_coverage(&db, from, covered_through, None, Some(source), None)
			.await
			.unwrap();
		assert_eq!(prefix.status, CoverageStatus::Collected, "{source}");
		let suffix = evaluate_events_coverage(
			&db,
			covered_through + Duration::milliseconds(1),
			tomorrow,
			None,
			Some(source),
			None,
		)
		.await
		.unwrap();
		assert_eq!(suffix.status, CoverageStatus::NotCollected, "{source}");
	}

	let requests = runtime.http.network_request_count();
	let future = ingest_events_window(
		&db,
		&runtime,
		tomorrow,
		tomorrow,
		None,
		None,
		Some(&sources),
	)
	.await
	.unwrap();
	assert!(
		future.source_errors.is_empty(),
		"{:?}",
		future.source_errors
	);
	assert_eq!(future.events_written, 0);
	assert_eq!(runtime.http.network_request_count(), requests);
}

#[test]
fn exact_reprints_survive_unrelated_headlines_including_short_titles() {
	for title in [
		"Starship launches",
		"SpaceX launches Starship Flight 15 over South Texas",
		"没有明确时间的报道称火箭起飞",
	] {
		let pair = [
			make_news_item(
				"https://early.test/story",
				title,
				"early.test",
				"2026-11-13T00:00:00Z",
			),
			make_news_item(
				"https://late.test/story",
				title,
				"late.test",
				"2026-11-13T02:00:00Z",
			),
		];
		let mut crowded = pair.to_vec();
		for number in 1..=70 {
			crowded.push(make_news_item(
				&format!("https://different.test/{number}"),
				&format!("Council approves library project {number}"),
				"different.test",
				"2026-11-13T01:00:00Z",
			));
		}

		let crowded_groups = cluster_near_copies(&crowded);
		let reprints = crowded_groups
			.iter()
			.find(|group| group.canonical_title == title)
			.unwrap();
		assert_eq!(reprints.item_count, 2, "{title}");
		assert_eq!(
			cluster_near_copies(&pair).as_slice(),
			std::slice::from_ref(reprints)
		);
	}
}

#[test]
fn news_summary_discloses_when_fuzzy_candidates_are_skipped() {
	use plumb_atlas::events::evaluate_window_coverage;
	use plumb_atlas::events::summarize_news_items;

	let at = "2026-11-13T00:00:00Z";
	let items: Vec<_> = (b'a'..=b'z')
		.flat_map(|letter| {
			(b'a'..=b'c').map(move |suffix| {
				let word = format!("z{}{}", char::from(letter), char::from(suffix));
				make_news_item(
					&format!("https://example.test/{word}"),
					&format!("Anchor {word} ze{word} zy{word} zz{word}"),
					"example.test",
					at,
				)
			})
		})
		.collect();
	let coverage = evaluate_window_coverage(ts(at), ts(at), Vec::new());
	let summary = summarize_news_items(
		"subject",
		ts(at),
		ts(at),
		&items,
		items.len() as u64,
		Vec::new(),
		coverage,
	);
	assert_eq!(summary.distinct_group_count, items.len() as u64);
	assert!(summary.fuzzy_search_capped);
	assert!(
		summary
			.grouping_caveat
			.contains("may leave reprints in separate clusters")
	);
}

#[tokio::test]
async fn capped_news_summary_identifies_the_cutoff_and_missing_days() {
	use leptoskit_db::Connection;
	use leptoskit_db::Statement;

	let db = test_db().await;
	let tx = db.begin().await.unwrap();
	tx.execute(Statement::new(
		"WITH RECURSIVE links(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM links WHERE n<2002)
		INSERT INTO atlas_news_items (id, item_key, source_id, source_slug, query_key, url,
			title, normalized_title, publisher, first_seen_at, mentioned_places, fetched_at, created_at, updated_at)
		SELECT randomblob(16), printf('gdelt-doc-2|v2|%06d', n), atlas_sources.id, atlas_sources.slug, 'busy',
			printf('https://example.test/a/%d', n), printf('Council vote %d', n),
			printf('council vote %d', n), 'example.test',
			CASE WHEN n<=1000 THEN '2026-11-13T00:00:00.000Z' WHEN n<=2001 THEN '2026-11-14T00:00:00.000Z'
			ELSE '2026-11-15T00:00:00.000Z' END, '[]', '2026-11-16T00:00:00.000Z',
			'2026-11-16T00:00:00.000Z', '2026-11-16T00:00:00.000Z'
		FROM links JOIN atlas_sources ON atlas_sources.slug='gdelt-doc-2'",
		vec![],
	))
	.await
	.unwrap();
	tx.commit().await.unwrap();

	let summary = plumb_atlas::context_ingest::read_news_summary(
		&db,
		"busy",
		ts("2026-11-13T00:00:00Z"),
		ts("2026-11-15T23:59:59.999Z"),
	)
	.await
	.unwrap();
	assert_eq!(summary.raw_item_count, 2002);
	assert_eq!(summary.summarized_item_count, 2000);
	assert_eq!(summary.days.len(), 2);
	assert_eq!(summary.days[1].item_count, 1000);
	let response = serde_json::to_value(&summary).unwrap();
	assert_eq!(response["summarized_through"], "2026-11-14T00:00:00Z");
	let note = response["breakdown_note"].as_str().unwrap();
	assert!(
		note.contains("2026-11-13") && note.contains("2026-11-14"),
		"{note}"
	);
	assert!(
		note.contains("may be incomplete") && note.contains("missing"),
		"{note}"
	);
}
