//! Offline integration and unit tests for Plumb atlas world events and news
//! coverage.
//!
//! Uses only small recorded text fixtures served over loopback HTTP — zero
//! external network requests and zero secrets.

#![expect(
	clippy::too_many_lines,
	reason = "end-to-end integration tests verify multi-step flows sequentially"
)]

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
use leptoskit_rpc as rpc;
use plumb_atlas::MIGRATIONS;
use plumb_atlas::SERVICE;
use plumb_atlas::context_ingest::ContextRuntime;
use plumb_atlas::context_ingest::ingest_events_window;
use plumb_atlas::context_ingest::ingest_news_window;
use plumb_atlas::context_ingest::register_context_runtime;
use plumb_atlas::context_ops::EnqueueEventsIngest;
use plumb_atlas::context_ops::EnqueueNewsIngest;
use plumb_atlas::context_ops::EventCountsByDay;
use plumb_atlas::context_ops::EventsNearby;
use plumb_atlas::context_ops::NewsForQuery;
use plumb_atlas::context_ops::NewsSummary as NewsSummaryOp;
use plumb_atlas::eonet::SOURCE_NASA_EONET;
use plumb_atlas::events::CoverageStatus;
use plumb_atlas::events::EventKind;
use plumb_atlas::events::EventTimeline;
use plumb_atlas::events::EventsPage;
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
use plumb_atlas::schema::AtlasEvent;
use plumb_atlas::schema::AtlasNewsItem;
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
}

#[derive(Debug, Deserialize)]
struct GdeltParams {
	query: Option<String>,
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
								WIKI_PORTAL_FIXTURE,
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
						let body = if params
							.query
							.as_deref()
							.is_some_and(|q| q.to_ascii_lowercase().contains("nothinghere"))
						{
							"{}"
						} else {
							GDELT_FIXTURE
						};
						(
							StatusCode::OK,
							[(header::CONTENT_TYPE, "application/json")],
							body,
						)
							.into_response()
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
	// Expected groups:
	// 1) items[0], items[1], items[2], items[6] (items[6] has exact normalized match to items[2]!)
	// Wait: items[6] matches items[2]'s exact normalized title; test a distinct wording >48h apart too!
	assert!(
		groups
			.iter()
			.any(|g| g.item_count >= 3 && g.distinct_publishers >= 3)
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
	assert_eq!(summary1.by_source[SOURCE_USGS_EARTHQUAKES], 5);
	assert_eq!(summary1.by_source[SOURCE_NASA_EONET], 3);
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
	assert!(empty_collected.coverage.note.contains("no matching items"));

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
			"limit": 2,
			"offset": 0,
		}),
	)
	.await;
	assert_eq!(status, 200, "{body}");
	let p1: EventsPage = serde_json::from_str(&body).unwrap();
	assert_eq!(p1.items.len(), 2);
	assert!(p1.has_more);
	assert_eq!(p1.next_offset, Some(2));

	let (status, body) = rpc_post(
		service_addr,
		"events_nearby",
		json!({
			"lat": 31.40,
			"lon": 34.47,
			"radius_km": 300.0,
			"from": from,
			"to": to,
			"limit": 2,
			"offset": 2,
		}),
	)
	.await;
	assert_eq!(status, 200, "{body}");
	let p2: EventsPage = serde_json::from_str(&body).unwrap();
	assert_eq!(p2.items.len(), 2);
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
	assert!(
		timeline
			.counts_by_kind
			.get("armed_conflict")
			.copied()
			.unwrap_or(0)
			>= 3
	);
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
		offset: Some(0),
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
async fn news_pull_through_caching_summary_and_coverage_honesty() {
	let temp = tempfile::tempdir().expect("tempdir");
	let (mock_addr, mock_state) = start_mock_upstream().await;
	let runtime = mock_context_runtime(mock_addr, temp.path());
	let rt_key = format!("news-test-{}", uuid::Uuid::new_v4());
	register_context_runtime(rt_key.clone(), runtime);

	let db = test_db().await;
	let service_addr = start_atlas_http(db.clone(), temp.path()).await;
	let from = ts("2026-11-13T00:00:00Z");
	let to = ts("2026-11-14T23:59:59Z");

	// 1. Summary before collection reports NotCollected.
	let (status, body) = rpc_post(
		service_addr,
		"news_summary",
		json!({ "query": "Starship", "from": from, "to": to }),
	)
	.await;
	assert_eq!(status, 200, "{body}");
	let before_sum: NewsSummary = serde_json::from_str(&body).unwrap();
	assert_eq!(before_sum.raw_item_count, 0);
	assert_eq!(before_sum.coverage.status, CoverageStatus::NotCollected);

	// 2. First pull-through `news_for_query` fetches from mock GDELT (2 UTC day slices).
	let (status, body) = rpc_post(
		service_addr,
		"news_for_query",
		json!({
			"query": "Starship",
			"from": from,
			"to": to,
			"limit": 3,
			"offset": 0,
			"runtime_key": rt_key,
		}),
	)
	.await;
	assert_eq!(status, 200, "{body}");
	let first_page: NewsPage = serde_json::from_str(&body).unwrap();
	assert!(first_page.fetched_from_upstream);
	assert_eq!(first_page.items.len(), 3);
	assert!(first_page.has_more);
	assert_eq!(first_page.next_offset, Some(3));
	assert_eq!(first_page.coverage.status, CoverageStatus::Collected);
	assert!(
		first_page
			.epistemic_note
			.contains("not that the reported event occurred")
	);
	let hits_after_first = mock_state.gdelt_hits.load(Ordering::SeqCst);
	assert_eq!(hits_after_first, 2);

	// 3. Second call for the same query and window (page 2) makes ZERO network requests!
	let (status, body) = rpc_post(
		service_addr,
		"news_for_query",
		json!({
			"query": "  starship  ",
			"from": from,
			"to": to,
			"limit": 3,
			"offset": 3,
			"runtime_key": rt_key,
		}),
	)
	.await;
	assert_eq!(status, 200, "{body}");
	let second_page: NewsPage = serde_json::from_str(&body).unwrap();
	assert!(!second_page.fetched_from_upstream);
	assert_eq!(second_page.items.len(), 3);
	assert!(!second_page.has_more);
	assert_eq!(second_page.next_offset, None);
	assert_eq!(
		mock_state.gdelt_hits.load(Ordering::SeqCst),
		hits_after_first
	);

	// 4. News summary shows raw count vs heuristic near-copy groups & distinct publishers.
	let (status, body) = rpc_post(
		service_addr,
		"news_summary",
		json!({ "query": "Starship", "from": from, "to": to }),
	)
	.await;
	assert_eq!(status, 200, "{body}");
	let summary: NewsSummary = serde_json::from_str(&body).unwrap();
	assert_eq!(summary.coverage.status, CoverageStatus::Collected);
	assert_eq!(summary.raw_item_count, 6);
	assert_eq!(summary.distinct_publisher_count, 6);
	assert_eq!(summary.distinct_group_count, 4);
	assert!(summary.grouping_is_heuristic);
	assert!(summary.grouping_caveat.contains("translated reprints"));
	assert_eq!(summary.days.len(), 2);
	assert_eq!(summary.groups[0].item_count, 3);
	assert_eq!(summary.groups[0].distinct_publishers, 3);

	// 5. Query that returns 0 articles records Collected (not NotCollected), and second call skips network.
	let (status, body) = rpc_post(
		service_addr,
		"news_for_query",
		json!({
			"query": "nothinghere",
			"from": from,
			"to": from,
			"runtime_key": rt_key,
		}),
	)
	.await;
	assert_eq!(status, 200, "{body}");
	let empty_1: NewsPage = serde_json::from_str(&body).unwrap();
	assert!(empty_1.fetched_from_upstream);
	assert_eq!(empty_1.items.len(), 0);
	assert_eq!(empty_1.coverage.status, CoverageStatus::Collected);
	let hits_after_empty = mock_state.gdelt_hits.load(Ordering::SeqCst);

	let (status, body) = rpc_post(
		service_addr,
		"news_for_query",
		json!({
			"query": "nothinghere",
			"from": from,
			"to": from,
			"runtime_key": rt_key,
		}),
	)
	.await;
	assert_eq!(status, 200, "{body}");
	let empty_2: NewsPage = serde_json::from_str(&body).unwrap();
	assert!(!empty_2.fetched_from_upstream);
	assert_eq!(empty_2.coverage.status, CoverageStatus::Collected);
	assert_eq!(
		mock_state.gdelt_hits.load(Ordering::SeqCst),
		hits_after_empty
	);

	// 6. Verify built-in sources catalogue contains all four new sources.
	let (status, body) = rpc_post(service_addr, "list_sources", json!({})).await;
	assert_eq!(status, 200, "{body}");
	let all_sources: Vec<SourceRecord> = serde_json::from_str(&body).unwrap();
	for expected in [
		SOURCE_GDELT_DOC,
		SOURCE_WIKIPEDIA_CURRENT_EVENTS,
		SOURCE_USGS_EARTHQUAKES,
		SOURCE_NASA_EONET,
	] {
		assert!(
			all_sources.iter().any(|s| s.slug == expected),
			"missing built-in source {expected}"
		);
	}

	let _ = NewsForQuery {
		query: "Starship".to_owned(),
		from,
		to,
		limit: None,
		offset: None,
		runtime_key: None,
	};
	let _ = NewsSummaryOp {
		query: "Starship".to_owned(),
		from,
		to,
	};
}

#[tokio::test(flavor = "multi_thread")]
async fn events_and_news_background_jobs_resume_after_midway_failure() {
	let temp = tempfile::tempdir().expect("tempdir");
	let (mock_addr, mock_state) = start_mock_upstream().await;
	let runtime = mock_context_runtime(mock_addr, temp.path());
	let rt_key = format!("job-resume-{}", uuid::Uuid::new_v4());
	register_context_runtime(rt_key.clone(), runtime.clone());

	let db = test_db().await;
	let service_addr = start_atlas_http(db.clone(), temp.path()).await;

	// 1. Events background job: crash inside step 2 (`events_source_nasa-eonet`) after USGS completed.
	let (status, body) = rpc_post(
		service_addr,
		"enqueue_events_ingest",
		json!({
			"from": "2023-10-07T00:00:00Z",
			"to": "2023-10-08T23:59:59Z",
			"runtime_key": rt_key,
		}),
	)
	.await;
	assert_eq!(status, 200, "{body}");

	let jobs = rpc::testing::TestJobs::new(&db).service(Some(SERVICE));
	jobs.kill_in_step("events_source_nasa-eonet");
	jobs.run_jobs_until_idle().await;

	assert_eq!(mock_state.usgs_hits.load(Ordering::SeqCst), 1);
	let rows = jobs.all().await;
	assert_eq!(rows.len(), 1);
	assert_ne!(format!("{:?}", rows[0].state), "Done");

	jobs.advance(Duration::from_secs(65)).await;
	jobs.run_jobs_until_idle().await;

	let rows = jobs.all().await;
	assert_eq!(format!("{:?}", rows[0].state), "Done");
	// USGS checkpoint was skipped on resume (still 1 hit!), while EONET & Wikipedia completed.
	assert_eq!(mock_state.usgs_hits.load(Ordering::SeqCst), 1);
	assert_eq!(mock_state.eonet_hits.load(Ordering::SeqCst), 1);
	assert_eq!(mock_state.wiki_portal_hits.load(Ordering::SeqCst), 1);
	assert!(AtlasEvent::query().count(&db).await.unwrap() >= 12);

	// 2. News background job: 3-day window, crash inside slice 1 after slice 0 checkpoints.
	let (status, body) = rpc_post(
		service_addr,
		"enqueue_news_ingest",
		json!({
			"query": "Starship",
			"from": "2026-11-13T00:00:00Z",
			"to": "2026-11-15T23:59:59Z",
			"runtime_key": rt_key,
		}),
	)
	.await;
	assert_eq!(status, 200, "{body}");

	jobs.kill_in_step("gdelt_slice_1_20261114000000_20261114235959");
	jobs.run_jobs_until_idle().await;
	let hits_at_crash = mock_state.gdelt_hits.load(Ordering::SeqCst);
	assert!(
		(1..=2).contains(&hits_at_crash),
		"expected slice 0 done and slice 2 not yet started at crash, got {hits_at_crash} hits"
	);
	let jobs_at_crash = jobs.all().await;
	assert_eq!(jobs_at_crash.len(), 2);
	assert!(
		jobs_at_crash
			.iter()
			.any(|j| format!("{:?}", j.state) != "Done"),
		"news job must not be Done immediately after midway crash"
	);
	// Atomic publication: no half-finished news rows are visible before the final publish step.
	assert_eq!(AtlasNewsItem::query().count(&db).await.unwrap(), 0);

	jobs.advance(Duration::from_secs(65)).await;
	jobs.run_jobs_until_idle().await;

	let all_jobs = jobs.all().await;
	assert_eq!(all_jobs.len(), 2);
	assert!(all_jobs.iter().all(|j| format!("{:?}", j.state) == "Done"));
	assert_eq!(mock_state.gdelt_hits.load(Ordering::SeqCst), 3);
	assert_eq!(AtlasNewsItem::query().count(&db).await.unwrap(), 6);

	// Idempotent direct re-collection leaves exact same count.
	let re = ingest_news_window(
		&db,
		&runtime,
		"Starship",
		ts("2026-11-13T00:00:00Z"),
		ts("2026-11-15T23:59:59Z"),
		true,
	)
	.await
	.expect("idempotent skip");
	assert!(re.already_covered);
	assert_eq!(AtlasNewsItem::query().count(&db).await.unwrap(), 6);

	let _ = EnqueueEventsIngest {
		from: ts("2023-10-07T00:00:00Z"),
		to: ts("2023-10-08T23:59:59Z"),
		lat: None,
		lon: None,
		radius_km: None,
		min_magnitude: None,
		sources: None,
		runtime_key: None,
	};
	let _ = EnqueueNewsIngest {
		query: "Starship".to_owned(),
		from: ts("2026-11-13T00:00:00Z"),
		to: ts("2026-11-14T23:59:59Z"),
		runtime_key: None,
	};
}

#[tokio::test(flavor = "multi_thread")]
async fn news_pull_through_enforces_bounds_and_cooldown() {
	let temp = tempfile::tempdir().expect("tempdir");
	let (mock_addr, mock_state) = start_mock_upstream().await;
	let runtime = mock_context_runtime(mock_addr, temp.path());
	let rt_key = format!("news-bounds-{}", uuid::Uuid::new_v4());
	register_context_runtime(rt_key.clone(), runtime);

	let db = test_db().await;
	let service_addr = start_atlas_http(db.clone(), temp.path()).await;

	// 1. Oversized query (> 120 chars) rejected before touching upstream.
	let long_query = "a".repeat(121);
	let (status, _body) = rpc_post(
		service_addr,
		"news_for_query",
		json!({
			"query": long_query,
			"from": "2026-11-13T00:00:00Z",
			"to": "2026-11-14T23:59:59Z",
			"runtime_key": rt_key,
		}),
	)
	.await;
	assert_ne!(status, 200);
	assert_eq!(mock_state.gdelt_hits.load(Ordering::SeqCst), 0);

	// 2. Oversized pull-through window (> 14 days) rejected before touching upstream.
	let (status, _body) = rpc_post(
		service_addr,
		"news_for_query",
		json!({
			"query": "Starship",
			"from": "2026-10-01T00:00:00Z",
			"to": "2026-11-15T23:59:59Z",
			"runtime_key": rt_key,
		}),
	)
	.await;
	assert_ne!(status, 200);
	assert_eq!(mock_state.gdelt_hits.load(Ordering::SeqCst), 0);

	// 3. Oversized pagination offset (> 10,000) rejected before touching upstream.
	let (status, _body) = rpc_post(
		service_addr,
		"news_for_query",
		json!({
			"query": "Starship",
			"from": "2026-11-13T00:00:00Z",
			"to": "2026-11-14T23:59:59Z",
			"offset": 10_001,
			"runtime_key": rt_key,
		}),
	)
	.await;
	assert_ne!(status, 200);
	assert_eq!(mock_state.gdelt_hits.load(Ordering::SeqCst), 0);

	// 4. Valid 2-day pull-through fetch succeeds and commits rows + coverage atomically.
	let (status, body) = rpc_post(
		service_addr,
		"news_for_query",
		json!({
			"query": "Starship",
			"from": "2026-11-13T00:00:00Z",
			"to": "2026-11-14T23:59:59Z",
			"runtime_key": rt_key,
		}),
	)
	.await;
	assert_eq!(status, 200, "{body}");
	let fetched_hits = mock_state.gdelt_hits.load(Ordering::SeqCst);
	assert_eq!(fetched_hits, 2);

	// 5. Repeat of the covered window serves from SQLite with 0 upstream hits (not blocked by cooldown).
	let (status, body) = rpc_post(
		service_addr,
		"news_for_query",
		json!({
			"query": "Starship",
			"from": "2026-11-13T00:00:00Z",
			"to": "2026-11-14T23:59:59Z",
			"runtime_key": rt_key,
		}),
	)
	.await;
	assert_eq!(status, 200, "{body}");
	let cached: NewsPage = serde_json::from_str(&body).unwrap();
	assert!(!cached.fetched_from_upstream);
	assert_eq!(mock_state.gdelt_hits.load(Ordering::SeqCst), fetched_hits);

	// 6. Immediate uncollected window for the SAME query is blocked by the 300s cooldown with 0 hits.
	let (status, _body) = rpc_post(
		service_addr,
		"news_for_query",
		json!({
			"query": "Starship",
			"from": "2026-11-15T00:00:00Z",
			"to": "2026-11-16T23:59:59Z",
			"runtime_key": rt_key,
		}),
	)
	.await;
	assert_ne!(status, 200);
	assert_eq!(mock_state.gdelt_hits.load(Ordering::SeqCst), fetched_hits);
}
