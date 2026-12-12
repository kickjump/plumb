//! Offline integration tests for the Plumb atlas service.
//!
//! Uses only small recorded text fixtures (JSON/XML) and in-memory synthetic
//! GeoTIFF/image payloads served over loopback HTTP — zero external network
//! requests and zero secrets.

use std::collections::BTreeMap;
use std::io::Write;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
use std::time::Duration;

use chrono::DateTime;
use chrono::Utc;
use flate2::Compression;
use flate2::write::ZlibEncoder;
use leptoskit_axum::axum::Router;
use leptoskit_axum::axum::body::Body;
use leptoskit_axum::axum::extract::State;
use leptoskit_axum::axum::http::HeaderValue;
use leptoskit_axum::axum::http::Request;
use leptoskit_axum::axum::http::StatusCode;
use leptoskit_axum::axum::http::header;
use leptoskit_axum::axum::response::IntoResponse;
use leptoskit_axum::axum::response::Response;
use leptoskit_axum::axum::routing::get;
use leptoskit_axum::axum::routing::post;
use leptoskit_axum::tower::ServiceExt;
use leptoskit_db::Db;
use leptoskit_rpc as rpc;
use plumb_atlas::MIGRATIONS;
use plumb_atlas::SERVICE;
use plumb_atlas::elevation::decode_terrarium;
use plumb_atlas::elevation::decode_terrarium_png;
use plumb_atlas::elevation::encode_terrarium;
use plumb_atlas::elevation::encode_terrarium_png;
use plumb_atlas::elevation::sample_terrarium_png_at_lat_lon;
use plumb_atlas::elevation::xyz_for_lat_lon;
use plumb_atlas::http_client::HttpClientConfig;
use plumb_atlas::http_client::PoliteHttpClient;
use plumb_atlas::ingest::AtlasRuntime;
use plumb_atlas::ingest::GibsCacheBudget;
use plumb_atlas::ingest::SOURCE_COPERNICUS_GLO30;
use plumb_atlas::ingest::SOURCE_NASA_GIBS;
use plumb_atlas::ingest::SOURCE_OSM_OVERPASS;
use plumb_atlas::ingest::ingest_osm_history;
use plumb_atlas::ingest::ingest_terrain_area;
use plumb_atlas::ingest::record_coverage;
use plumb_atlas::ingest::register_runtime;
use plumb_atlas::ingest::seed_builtin_sources;
use plumb_atlas::ingest::tile_key;
use plumb_atlas::ops::AttributionForArea;
use plumb_atlas::ops::CoverageForArea;
use plumb_atlas::ops::FeaturesAsOf;
use plumb_atlas::ops::FeaturesInRange;
use plumb_atlas::ops::IngestOsmHistoryJob;
use plumb_atlas::ops::ListSources;
use plumb_atlas::osm::parse_height_m;
use plumb_atlas::osm::parse_levels;
use plumb_atlas::osm::parse_overpass_json;
use plumb_atlas::schema::AtlasCoverage;
use plumb_atlas::schema::AtlasFeature;
use plumb_atlas::schema::AtlasTile;
use plumb_atlas::terrain::COPERNICUS_TERRAIN_LAYER;
use plumb_atlas::terrain::COPERNICUS_TERRAIN_TIME_KEY;
use plumb_atlas::terrain::GeoTiffGrid;
use plumb_atlas::terrain::encode_test_geotiff;
use plumb_atlas::types::BBox;
use plumb_atlas::types::FeatureKind;
use plumb_atlas::types::SourceRecord;
use plumb_atlas::types::ValidityMeaning;
use plumb_atlas::types::interval_contains;
use plumb_atlas::types::interval_overlaps;
use plumb_atlas::types::to_geojson_collection;
use rpc::server::Anonymous;
use rpc::server::Role;
use rpc::server::Roles;
use rpc::server::ServiceCallers;
use serde_json::Value;
use serde_json::json;

const STARBASE_BASELINE: &str = include_str!("fixtures/osm_baseline_starbase.json");
const STARBASE_ADIFF: &str = include_str!("fixtures/osm_adiff_starbase.xml");
const ROTTERDAM_BUILDINGS: &str = include_str!("fixtures/osm_rotterdam_buildings.json");
const PREFIX: &str = "/_leptoskit/services/atlas";

fn ts(iso: &str) -> DateTime<Utc> {
	DateTime::parse_from_rfc3339(iso)
		.expect("valid RFC 3339")
		.with_timezone(&Utc)
}

fn starbase_bbox() -> BBox {
	BBox::new(-97.20, 25.95, -97.12, 26.03).expect("valid Starbase bbox")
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
struct MockUpstreamState {
	overpass_baseline_hits: Arc<AtomicUsize>,
	overpass_adiff_hits: Arc<AtomicUsize>,
	gibs_hits: Arc<AtomicUsize>,
	dem_hits: Arc<AtomicUsize>,
	dem_bytes: Arc<Vec<u8>>,
}

async fn start_mock_upstream(dem_bytes: Vec<u8>) -> (SocketAddr, MockUpstreamState) {
	let state = MockUpstreamState {
		overpass_baseline_hits: Arc::new(AtomicUsize::new(0)),
		overpass_adiff_hits: Arc::new(AtomicUsize::new(0)),
		gibs_hits: Arc::new(AtomicUsize::new(0)),
		dem_hits: Arc::new(AtomicUsize::new(0)),
		dem_bytes: Arc::new(dem_bytes),
	};

	let router = Router::new()
		.route(
			"/overpass/api/interpreter",
			post(|State(state): State<MockUpstreamState>, body: String| {
				async move {
					if body.contains("adiff") {
						state.overpass_adiff_hits.fetch_add(1, Ordering::SeqCst);
						(
							StatusCode::OK,
							[(header::CONTENT_TYPE, "application/osm3s+xml")],
							STARBASE_ADIFF,
						)
							.into_response()
					} else {
						state.overpass_baseline_hits.fetch_add(1, Ordering::SeqCst);
						(
							StatusCode::OK,
							[(header::CONTENT_TYPE, "application/json")],
							STARBASE_BASELINE,
						)
							.into_response()
					}
				}
			}),
		)
		.route(
			"/gibs/{layer}/default/{date}/{matrix}/{z}/{row}/{col_file}",
			get(|State(state): State<MockUpstreamState>| {
				async move {
					state.gibs_hits.fetch_add(1, Ordering::SeqCst);
					let mut resp = Response::builder()
						.status(StatusCode::OK)
						.header(header::CONTENT_TYPE, "image/jpeg")
						.header(
							"layer-identifier-actual",
							"VIIRS_NOAA20_CorrectedReflectance_TrueColor_v2.1_STD",
						)
						.header("layer-time-actual", "2023-10-07T00:00:00Z")
						.body(leptoskit_axum::axum::body::Body::from(vec![
							0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F',
						]))
						.expect("gibs mock response");
					resp.headers_mut()
						.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
					resp
				}
			}),
		)
		.route(
			"/dem/{folder}/{file}",
			get(|State(state): State<MockUpstreamState>| {
				async move {
					state.dem_hits.fetch_add(1, Ordering::SeqCst);
					(
						StatusCode::OK,
						[(header::CONTENT_TYPE, "image/tiff")],
						(*state.dem_bytes).clone(),
					)
						.into_response()
				}
			}),
		)
		.with_state(state.clone());

	let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
		.await
		.expect("bind mock upstream");
	let addr = listener.local_addr().expect("mock local addr");
	tokio::spawn(async move {
		leptoskit_axum::axum::serve(listener, router)
			.await
			.expect("mock upstream serves");
	});
	(addr, state)
}

#[tokio::test]
async fn atlas_respects_split_server_roles_and_explicit_cache() {
	let db = test_db().await;
	let cache = tempfile::tempdir().unwrap();
	let runtime = AtlasRuntime::with_cache_dir(cache.path().into()).unwrap();
	assert_eq!(runtime.http.cache_dir(), cache.path());
	for role in [Role::Web, Role::Live, Role::Worker] {
		let (router, _) = plumb_atlas::routes(
			db.clone(),
			Some("https://app.test"),
			runtime.clone(),
			Roles::only([role]),
		);
		let tile = Request::get(format!("{PREFIX}/features/invalid/0/0"))
			.body(Body::empty())
			.unwrap();
		let events = Request::get(format!("{PREFIX}/live/events"))
			.header("origin", "https://elsewhere.test")
			.body(Body::empty())
			.unwrap();
		assert_eq!(
			router.clone().oneshot(tile).await.unwrap().status(),
			if role == Role::Web {
				StatusCode::BAD_REQUEST
			} else {
				StatusCode::NOT_FOUND
			}
		);
		assert_eq!(
			router.oneshot(events).await.unwrap().status(),
			if role == Role::Live {
				StatusCode::FORBIDDEN
			} else {
				StatusCode::NOT_FOUND
			}
		);
	}
}

async fn start_atlas_http(db: Db, runtime: AtlasRuntime) -> SocketAddr {
	let (router, live) = plumb_atlas::routes_with(
		db,
		Some("http://app.test"),
		runtime,
		ServiceCallers::new(Anonymous),
		Roles::ALL,
	);
	live.start().await.expect("live starts");
	let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
		.await
		.expect("bind atlas");
	let addr = listener.local_addr().expect("atlas local addr");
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

#[test]
fn atlas_public_rpc_operations_are_read_only() {
	let operations = rpc::server::registrations_in(Some(SERVICE))
		.unwrap()
		.into_iter()
		.filter(|operation| !operation.is_builtin())
		.collect::<Vec<_>>();
	assert!(
		operations
			.iter()
			.any(|operation| operation.name == "list_sources")
	);
	let writes = operations
		.into_iter()
		.filter(|operation| operation.kind != rpc::Kind::Query)
		.map(|operation| operation.name)
		.collect::<Vec<_>>();
	assert_eq!(writes, [] as [&str; 0]);
}

#[test]
fn validity_interval_edges_are_half_open() {
	let t0 = ts("2019-01-01T00:00:00Z");
	let t1 = ts("2019-06-15T14:00:00Z");
	let t2 = ts("2019-12-28T22:45:25Z");

	// Before valid_from -> excluded
	assert!(!interval_contains(t0, Some(t1), ts("2018-12-31T23:59:59Z")));
	// Exactly valid_from -> included
	assert!(interval_contains(t0, Some(t1), t0));
	// Just before valid_to -> included
	assert!(interval_contains(t0, Some(t1), ts("2019-06-15T13:59:59Z")));
	// Exactly valid_to -> excluded (half-open [valid_from, valid_to))
	assert!(!interval_contains(t0, Some(t1), t1));
	// Open-ended -> included forever after valid_from
	assert!(interval_contains(t1, None, t2));
	assert!(interval_contains(t1, None, ts("2099-01-01T00:00:00Z")));

	// Range overlap tests
	assert!(!interval_overlaps(t0, Some(t1), t1, t2));
	assert!(interval_overlaps(
		t0,
		Some(t1),
		ts("2019-06-15T13:59:59Z"),
		t2
	));
	assert!(interval_overlaps(t1, None, t0, t1));
}

#[test]
fn elevation_terrarium_encoding_round_trips_across_earth_range() {
	let test_elevations = [-430.5, -4.2, 0.0, 2.75, 134.125, 1345.0, 3776.24, 8848.86];

	for &elev in &test_elevations {
		let rgb = encode_terrarium(elev);
		let decoded = decode_terrarium(rgb);
		assert!(
			(decoded - elev).abs() <= 1.0 / 256.0 + 1e-9,
			"elevation {elev} decoded to {decoded}"
		);
	}

	let png = encode_terrarium_png(4, 2, &test_elevations).expect("encode png");
	let (w, h, decoded) = decode_terrarium_png(&png).expect("decode png");
	assert_eq!((w, h), (4, 2));

	for (expected, actual) in test_elevations.iter().zip(decoded.iter()) {
		assert!((expected - actual).abs() <= 0.005);
	}
}

#[test]
fn rotterdam_fixture_parses_heights_and_levels() {
	let parsed = parse_overpass_json(ROTTERDAM_BUILDINGS.as_bytes(), ts("2023-08-01T00:00:00Z"))
		.expect("parse rotterdam fixture");
	assert_eq!(parsed.len(), 3);

	let by_id: BTreeMap<&str, _> = parsed
		.iter()
		.map(|f| (f.source_feature_id.as_str(), f))
		.collect();

	assert_eq!(by_id["way/2001"].height_m, Some(40.0));
	assert_eq!(by_id["way/2001"].levels, Some(11.0));
	assert_eq!(by_id["way/2002"].height_m, None);
	assert_eq!(by_id["way/2002"].levels, Some(6.0));
	assert_eq!(by_id["way/2003"].height_m, None);
	assert_eq!(by_id["way/2003"].levels, None);

	// Additional height/level edge formats
	assert!((parse_height_m("12.5 m").unwrap() - 12.5).abs() < 1e-6);
	assert!((parse_height_m("14,2").unwrap() - 14.2).abs() < 1e-6);
	assert!((parse_height_m("10 ft").unwrap() - 3.048).abs() < 1e-6);
	assert!((parse_height_m("10'6\"").unwrap() - 3.2004).abs() < 1e-4);
	assert_eq!(parse_levels("3;4"), Some(3.0));
}

#[test]
fn geotiff_predictor3_deflate_decodes_accurately() {
	// Build a minimal 4x2 little-endian Float32 Deflate Predictor=3 GeoTIFF in memory.
	let width = 4_u32;
	let height = 2_u32;
	let samples: Vec<f32> = vec![10.5, 11.25, 12.0, 12.75, 20.0, 21.5, 23.0, 24.5];

	let mut raw = Vec::with_capacity(samples.len() * 4);

	for row in samples.chunks_exact(width as usize) {
		let mut plane_row = vec![0_u8; (width as usize) * 4];
		for (x, &val) in row.iter().enumerate() {
			let be = val.to_be_bytes();
			plane_row[x] = be[0];
			plane_row[width as usize + x] = be[1];
			plane_row[2 * width as usize + x] = be[2];
			plane_row[3 * width as usize + x] = be[3];
		}
		// Forward horizontal byte differencing (TIFF Tech Note 3).
		for i in (1..plane_row.len()).rev() {
			plane_row[i] = plane_row[i].wrapping_sub(plane_row[i - 1]);
		}
		raw.extend_from_slice(&plane_row);
	}

	let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
	encoder.write_all(&raw).expect("compress predictor3");
	let compressed = encoder.finish().expect("finish deflate");

	let pixel_scale_offset = 172_u32;
	let tiepoint_offset = 196_u32;
	let data_offset = 244_u32;
	let mut buf = Vec::new();
	buf.extend_from_slice(b"II");
	buf.extend_from_slice(&42_u16.to_le_bytes());
	buf.extend_from_slice(&8_u32.to_le_bytes());

	let entries: [(u16, u16, u32, u32); 12] = [
		(256, 4, 1, width),
		(257, 4, 1, height),
		(258, 3, 1, 32),
		(259, 3, 1, 8),
		(273, 4, 1, data_offset),
		(277, 3, 1, 1),
		(278, 4, 1, height),
		(279, 4, 1, compressed.len() as u32),
		(317, 3, 1, 3),
		(339, 3, 1, 3),
		(33550, 12, 3, pixel_scale_offset),
		(33922, 12, 6, tiepoint_offset),
	];
	buf.extend_from_slice(&(entries.len() as u16).to_le_bytes());
	for (tag, typ, count, val) in entries {
		buf.extend_from_slice(&tag.to_le_bytes());
		buf.extend_from_slice(&typ.to_le_bytes());
		buf.extend_from_slice(&count.to_le_bytes());
		buf.extend_from_slice(&val.to_le_bytes());
	}
	buf.extend_from_slice(&0_u32.to_le_bytes());
	while buf.len() < pixel_scale_offset as usize {
		buf.push(0);
	}
	for v in [0.25_f64, 0.5, 0.0] {
		buf.extend_from_slice(&v.to_le_bytes());
	}
	for v in [0.0_f64, 0.0, 0.0, 4.0, 52.0, 0.0] {
		buf.extend_from_slice(&v.to_le_bytes());
	}
	buf.extend_from_slice(&compressed);

	let grid = GeoTiffGrid::parse(&buf).expect("parse predictor3 deflate GeoTIFF");
	assert_eq!(grid.samples, samples);
}

async fn assert_feature_http_tiles(
	service_addr: SocketAddr,
	from: DateTime<Utc>,
	to: DateTime<Utc>,
) {
	let feature_z = plumb_atlas::feature_wire::FEATURE_ZOOM;
	let (covered, ..) = xyz_for_lat_lon(25.996, -97.157, feature_z);
	let (unknown, ..) = xyz_for_lat_lon(36.0, -20.0, feature_z);
	let tiles = format!("http://{service_addr}{PREFIX}/features/{feature_z}");
	let client = reqwest::Client::new();
	let missing = client
		.get(format!("{tiles}/{}/{}", unknown.x, unknown.y))
		.send()
		.await
		.unwrap();
	assert_eq!(missing.status(), StatusCode::NOT_FOUND);
	assert_eq!(missing.headers()[header::CACHE_CONTROL], "no-store");
	let covered_url = format!("{tiles}/{}/{}", covered.x, covered.y);
	let response = client.get(&covered_url).send().await.unwrap();
	assert_eq!(response.status(), StatusCode::OK);
	assert_eq!(
		response.headers()[header::CACHE_CONTROL],
		"public, max-age=31536000, immutable"
	);
	assert!(response.url().path().contains("/tiles/features-v1/"));
	let etag = response.headers()[header::ETAG].clone();
	let payload = response.bytes().await.unwrap();
	let tile = plumb_atlas::feature_wire::FeatureTile::decode(&payload).unwrap();
	assert!(
		tile.surveys
			.iter()
			.any(|survey| survey.from == from.timestamp() && survey.through == to.timestamp())
	);
	let cached = client
		.get(&covered_url)
		.header(header::IF_NONE_MATCH, etag)
		.send()
		.await
		.unwrap();
	assert_eq!(cached.status(), StatusCode::NOT_MODIFIED);
}

#[tokio::test(flavor = "multi_thread")]
async fn feature_lifecycle_and_idempotent_reingestion() {
	let temp = tempfile::tempdir().expect("tempdir");
	let (mock_addr, mock_state) = start_mock_upstream(Vec::new()).await;
	let runtime = AtlasRuntime {
		http: test_http(temp.path()),
		overpass_url: format!("http://{mock_addr}/overpass/api/interpreter"),
		copernicus_base_url: format!("http://{mock_addr}/dem"),
		gibs_base_url: format!("http://{mock_addr}/gibs"),
		gibs_cache: GibsCacheBudget::default(),
	};

	let db = test_db().await;
	let bbox = starbase_bbox();
	let from = ts("2019-01-01T00:00:00Z");
	let to = ts("2020-01-01T00:00:00Z");
	let service_addr = start_atlas_http(db.clone(), runtime.clone()).await;

	let summary1 = ingest_osm_history(&db, &runtime, bbox, from, to, 365)
		.await
		.expect("first OSM ingest");
	assert_eq!(summary1.steps_executed, 2);
	assert_eq!(summary1.deletions_recorded, 1);
	assert_eq!(mock_state.overpass_baseline_hits.load(Ordering::SeqCst), 1);
	assert_eq!(mock_state.overpass_adiff_hits.load(Ordering::SeqCst), 1);
	let rows_after_first = AtlasFeature::query().count(&db).await.unwrap();
	assert_eq!(rows_after_first, 6);
	assert_feature_http_tiles(service_addr, from, to).await;

	// Re-ingest: idempotent rows and zero extra network requests
	let _summary2 = ingest_osm_history(&db, &runtime, bbox, from, to, 365)
		.await
		.expect("idempotent re-ingest");
	assert_eq!(
		AtlasFeature::query().count(&db).await.unwrap(),
		rows_after_first
	);
	assert_eq!(mock_state.overpass_baseline_hits.load(Ordering::SeqCst), 1);
	assert_eq!(mock_state.overpass_adiff_hits.load(Ordering::SeqCst), 1);

	verify_starbase_as_of_queries(service_addr, bbox).await;
	verify_starbase_range_pagination(service_addr, bbox).await;
}

async fn verify_starbase_as_of_queries(service_addr: SocketAddr, bbox: BBox) {
	// 2019-01-01: two initial buildings, v1 of South Pad Shed (12m), no High Bay yet
	let (status, body) = rpc_post(
		service_addr,
		"features_as_of",
		json!({ "bbox": bbox, "as_of": "2019-01-01T00:00:00Z", "kinds": ["building"] }),
	)
	.await;
	assert_eq!(status, 200, "{body}");
	let page_2019: plumb_atlas::types::FeaturePage = serde_json::from_str(&body).unwrap();
	assert_eq!(page_2019.items.len(), 2);
	let shed_v1 = page_2019
		.items
		.iter()
		.find(|f| f.source_feature_id == "way/561982670")
		.expect("South Pad Shed v1 present");
	assert_eq!(shed_v1.source_version, 1);
	assert_eq!(shed_v1.height_m, Some(12.0));
	assert_eq!(shed_v1.interval_meaning, ValidityMeaning::RecordEdit);

	// 1 second before deletion: way/561982671 still exists; High Bay created; Shed is v2 (18m)
	let (status, body) = rpc_post(
		service_addr,
		"features_as_of",
		json!({ "bbox": bbox, "as_of": "2019-12-28T22:45:24Z", "kinds": ["building"] }),
	)
	.await;
	assert_eq!(status, 200, "{body}");
	let page_before_del: plumb_atlas::types::FeaturePage = serde_json::from_str(&body).unwrap();
	assert_eq!(page_before_del.items.len(), 3);
	let shed_v2 = page_before_del
		.items
		.iter()
		.find(|f| f.source_feature_id == "way/561982670")
		.expect("South Pad Shed v2");
	assert_eq!(shed_v2.source_version, 2);
	assert_eq!(shed_v2.height_m, Some(18.0));
	assert_eq!(shed_v2.levels, Some(2.0));

	// At exact deletion timestamp: way/561982671 is gone (half-open interval)
	let (status, body) = rpc_post(
		service_addr,
		"features_as_of",
		json!({ "bbox": bbox, "as_of": "2019-12-28T22:45:25Z", "kinds": ["building"] }),
	)
	.await;
	assert_eq!(status, 200, "{body}");
	let page_at_del: plumb_atlas::types::FeaturePage = serde_json::from_str(&body).unwrap();
	assert_eq!(page_at_del.items.len(), 2);
	assert!(
		page_at_del
			.items
			.iter()
			.all(|f| f.source_feature_id != "way/561982671")
	);

	let geojson = to_geojson_collection(&page_at_del.items, &page_at_del.sources);
	assert_eq!(geojson["type"], "FeatureCollection");
	assert_eq!(geojson["features"].as_array().unwrap().len(), 2);
	assert_eq!(geojson["attribution"][0]["slug"], SOURCE_OSM_OVERPASS);
}

async fn verify_starbase_range_pagination(service_addr: SocketAddr, bbox: BBox) {
	let (status, body) = rpc_post(
		service_addr,
		"features_in_range",
		json!({
			"bbox": bbox,
			"from": "2019-01-01T00:00:00Z",
			"to": "2020-01-01T00:00:00Z",
			"kinds": ["building"],
			"limit": 2,
			"offset": 0,
		}),
	)
	.await;
	assert_eq!(status, 200, "{body}");
	let p1: plumb_atlas::types::FeaturePage = serde_json::from_str(&body).unwrap();
	assert_eq!(p1.items.len(), 2);
	assert!(p1.has_more);
	assert_eq!(p1.next_offset, Some(2));

	let (status, body) = rpc_post(
		service_addr,
		"features_in_range",
		json!({
			"bbox": bbox,
			"from": "2019-01-01T00:00:00Z",
			"to": "2020-01-01T00:00:00Z",
			"kinds": ["building"],
			"limit": 2,
			"offset": 2,
		}),
	)
	.await;
	assert_eq!(status, 200, "{body}");
	let p2: plumb_atlas::types::FeaturePage = serde_json::from_str(&body).unwrap();
	assert_eq!(p2.items.len(), 2);
	assert!(!p2.has_more);
	assert_eq!(p2.next_offset, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn coverage_ledger_and_area_attribution() {
	let temp = tempfile::tempdir().expect("tempdir");
	let (mock_addr, _mock_state) = start_mock_upstream(Vec::new()).await;
	let runtime = AtlasRuntime {
		http: test_http(temp.path()),
		overpass_url: format!("http://{mock_addr}/overpass/api/interpreter"),
		copernicus_base_url: format!("http://{mock_addr}/dem"),
		gibs_base_url: format!("http://{mock_addr}/gibs"),
		gibs_cache: GibsCacheBudget::default(),
	};

	let db = test_db().await;
	let bbox = starbase_bbox();
	let from = ts("2019-01-01T00:00:00Z");
	let to = ts("2020-01-01T00:00:00Z");
	let service_addr = start_atlas_http(db.clone(), runtime.clone()).await;

	// Empty area coverage check before ingestion
	let (status, body) = rpc_post(
		service_addr,
		"coverage_for_area",
		json!({ "bbox": bbox, "layer": null }),
	)
	.await;
	assert_eq!(status, 200, "{body}");
	let empty_cov: plumb_atlas::types::CoverageReport = serde_json::from_str(&body).unwrap();
	assert_eq!(empty_cov.entries.len(), 0);
	assert!(empty_cov.summary.contains("No atlas data"));

	ingest_osm_history(&db, &runtime, bbox, from, to, 365)
		.await
		.expect("OSM ingest");

	// Attribution for Starbase returns OSM; an untouched ocean bbox returns none
	let (status, body) = rpc_post(
		service_addr,
		"attribution_for_area",
		json!({ "bbox": bbox }),
	)
	.await;
	assert_eq!(status, 200, "{body}");
	let attr: Vec<SourceRecord> = serde_json::from_str(&body).unwrap();
	assert_eq!(attr.len(), 1);
	assert_eq!(attr[0].slug, SOURCE_OSM_OVERPASS);
	assert!(attr[0].licence.contains("ODbL"));

	let ocean = BBox::new(-150.0, 0.0, -149.0, 1.0).unwrap();
	let (status, body) = rpc_post(
		service_addr,
		"attribution_for_area",
		json!({ "bbox": ocean }),
	)
	.await;
	assert_eq!(status, 200, "{body}");
	let ocean_attr: Vec<SourceRecord> = serde_json::from_str(&body).unwrap();
	assert_eq!(ocean_attr.len(), 0);

	assert_local_source_registration(&db, service_addr).await;

	// Coverage ledger reports honest date bounds
	let (status, body) = rpc_post(
		service_addr,
		"coverage_for_area",
		json!({ "bbox": bbox, "layer": "osm_history" }),
	)
	.await;
	assert_eq!(status, 200, "{body}");
	let cov: plumb_atlas::types::CoverageReport = serde_json::from_str(&body).unwrap();
	assert_ne!(cov.entries.len(), 0);
	assert!(cov.summary.contains("nothing before 2019-01-01"));

	// Verify client-side operation struct shapes remain exported.
	let _ = ListSources {};
	let _ = AttributionForArea { bbox };
	let _ = CoverageForArea { bbox, layer: None };
	let _ = FeaturesAsOf {
		bbox,
		as_of: from,
		kinds: Some(vec![FeatureKind::Building]),
		source: None,
		limit: Some(10),
		offset: Some(0),
	};
	let _ = FeaturesInRange {
		bbox,
		from,
		to,
		kinds: None,
		source: None,
		limit: None,
		offset: None,
	};
}

async fn assert_local_source_registration(db: &Db, service_addr: SocketAddr) {
	// An operator can register sources locally. Neither registration nor
	// replacing publisher attribution is available on the public router.
	let paid = SourceRecord {
		slug: "commercial-vhr-2026".to_owned(),
		name: "Commercial 30 cm Imagery".to_owned(),
		publisher: "Example Earth Imaging".to_owned(),
		licence: "Commercial-Enterprise".to_owned(),
		attribution_text: "© Example Earth Imaging".to_owned(),
		terms_summary: "Licensed for internal investigation display only; no redistribution."
			.to_owned(),
		url: "https://example.invalid/licence".to_owned(),
		kind: "imagery".to_owned(),
	};
	let (status, body) = rpc_post(service_addr, "register_source", json!({ "source": paid })).await;
	assert_eq!(status, 404, "{body}");
	let original = plumb_atlas::ingest::ensure_builtin_source(db, "pdok")
		.await
		.unwrap();
	let mut replacement = paid.clone();
	replacement.slug.clone_from(&original.slug);
	let (status, body) = rpc_post(
		service_addr,
		"register_source",
		json!({ "source": replacement }),
	)
	.await;
	assert_eq!(status, 404, "{body}");
	let retained = plumb_atlas::ingest::ensure_builtin_source(db, "pdok")
		.await
		.unwrap();
	assert_eq!(retained.licence, original.licence);
	assert_eq!(retained.attribution_text, original.attribution_text);
	plumb_atlas::ingest::upsert_source(db, &paid).await.unwrap();

	let (status, body) = rpc_post(service_addr, "list_sources", json!({})).await;
	assert_eq!(status, 200, "{body}");
	let all_sources: Vec<SourceRecord> = serde_json::from_str(&body).unwrap();
	assert!(all_sources.iter().any(|s| s.slug == "commercial-vhr-2026"));
}

#[tokio::test(flavor = "multi_thread")]
async fn background_ingest_job_resumes_after_midway_crash() {
	let temp = tempfile::tempdir().expect("tempdir");
	let (mock_addr, mock_state) = start_mock_upstream(Vec::new()).await;
	let runtime = AtlasRuntime {
		http: test_http(temp.path()),
		overpass_url: format!("http://{mock_addr}/overpass/api/interpreter"),
		copernicus_base_url: format!("http://{mock_addr}/dem"),
		gibs_base_url: format!("http://{mock_addr}/gibs"),
		gibs_cache: GibsCacheBudget::default(),
	};
	let rt_key = format!("resume-test-{}", uuid::Uuid::new_v4());
	register_runtime(rt_key.clone(), runtime.clone());

	let db = test_db().await;
	let bbox = starbase_bbox();

	rpc::enqueue(
		&db,
		IngestOsmHistoryJob {
			bbox,
			from: ts("2019-01-01T00:00:00Z"),
			to: ts("2020-01-01T00:00:00Z"),
			window_days: 365,
			runtime_key: Some(rt_key),
		},
	)
	.await
	.unwrap();

	let jobs = rpc::testing::TestJobs::new(&db).service(Some(SERVICE));
	// Kill worker inside step 1 (adiff), after step 0 (baseline) has already been checkpointed!
	jobs.kill_in_step("osm_adiff_1_20190101_20200101");
	jobs.run_jobs_until_idle().await;

	// Step 0 ran once and checkpointed; step 1 was killed before saving its checkpoint.
	assert_eq!(mock_state.overpass_baseline_hits.load(Ordering::SeqCst), 1);
	let job_rows = jobs.all().await;
	assert_eq!(job_rows.len(), 1);
	assert_ne!(format!("{:?}", job_rows[0].state), "Done");
	assert_eq!(
		AtlasFeature::query().count(&db).await.unwrap(),
		0,
		"an interrupted collection must not expose its baseline"
	);

	// Advance past the 60s worker lease so another worker takes over and resumes at step 1!
	jobs.advance(Duration::from_secs(65)).await;
	jobs.run_jobs_until_idle().await;

	let job_rows = jobs.all().await;
	assert_eq!(format!("{:?}", job_rows[0].state), "Done");
	// Step 0 was skipped on resume (still 1 hit!); step 1 completed!
	assert_eq!(mock_state.overpass_baseline_hits.load(Ordering::SeqCst), 1);
	assert_eq!(AtlasFeature::query().count(&db).await.unwrap(), 6);
}

async fn assert_invalid_tile_addresses(
	client: &reqwest::Client,
	service_addr: SocketAddr,
	tile_url: &str,
) {
	let base = format!("http://{service_addr}{PREFIX}");
	for path in [
		format!("{tile_url}.html"),
		format!("{base}/tiles/copernicus-glo-30/static/-1/0/0.png"),
		format!("{base}/tiles/unknown/static/12/0/0.png"),
		format!("{base}/gibs/VIIRS_NOAA20_CorrectedReflectance_TrueColor/2099-01-01/0/0/0.jpeg"),
		format!("{base}/gibs/VIIRS_NOAA20_CorrectedReflectance_TrueColor/2010-01-01/0/0/0.jpeg"),
		format!("{base}/gibs/VIIRS_NOAA20_CorrectedReflectance_TrueColor/2023-10-07/0/0/0.png"),
	] {
		let invalid = client.get(path).send().await.unwrap();
		assert_eq!(
			invalid.status(),
			StatusCode::BAD_REQUEST,
			"{}",
			invalid.url()
		);
		assert_eq!(invalid.headers()[header::CACHE_CONTROL], "no-store");
	}
}

#[tokio::test(flavor = "multi_thread")]
async fn terrain_tile_round_trip_and_gibs_pull_through_cache() {
	// Synthetic 1° x 1° DEM cell covering Rotterdam (N51 E004) with known constant elevation 123.5 m.
	let dem = encode_test_geotiff(4, 4, 4.0, 52.0, 0.25, 0.25, &[123.5_f32; 16]);
	let temp = tempfile::tempdir().expect("tempdir");
	let (mock_addr, mock_state) = start_mock_upstream(dem).await;
	let runtime = AtlasRuntime {
		http: test_http(temp.path()),
		overpass_url: format!("http://{mock_addr}/overpass/api/interpreter"),
		copernicus_base_url: format!("http://{mock_addr}/dem"),
		gibs_base_url: format!("http://{mock_addr}/gibs"),
		gibs_cache: GibsCacheBudget::default(),
	};

	let db = test_db().await;
	let rotterdam = BBox::new(4.46, 51.91, 4.50, 51.93).unwrap();
	let summary = ingest_terrain_area(&db, &runtime, rotterdam, 12)
		.await
		.expect("ingest terrain");
	assert!(summary.tiles_written >= 1);
	assert_eq!(mock_state.dem_hits.load(Ordering::SeqCst), 1);

	let (tile, ..) = xyz_for_lat_lon(51.92, 4.48, 12);
	let key = tile_key(
		COPERNICUS_TERRAIN_LAYER,
		COPERNICUS_TERRAIN_TIME_KEY,
		i32::from(tile.z),
		tile.x as i32,
		tile.y as i32,
	);
	let stored = AtlasTile::query()
		.filter(|row| row.tile_key.eq(key.clone()))
		.first(&db)
		.await
		.unwrap()
		.expect("stored terrain tile");
	assert_eq!(stored.source_slug, SOURCE_COPERNICUS_GLO30);
	let sampled = sample_terrarium_png_at_lat_lon(tile, &stored.data, 51.92, 4.48)
		.expect("sample terrain tile");
	assert!((sampled - 123.5).abs() < 0.01);

	// Serve stored terrain tile via plain HTTP GET with immutable caching + ETag + 304
	let service_addr = start_atlas_http(db.clone(), runtime).await;
	let client = reqwest::Client::new();
	let tile_url = format!(
		"http://{service_addr}{PREFIX}/tiles/{COPERNICUS_TERRAIN_LAYER}/{COPERNICUS_TERRAIN_TIME_KEY}/{}/{}/{}.png",
		tile.z, tile.x, tile.y
	);
	assert_invalid_tile_addresses(&client, service_addr, &tile_url).await;
	assert_eq!(mock_state.gibs_hits.load(Ordering::SeqCst), 0);
	let resp = client.get(&tile_url).send().await.unwrap();
	assert_eq!(resp.status(), 200);
	assert_eq!(
		resp.headers().get(header::CACHE_CONTROL).unwrap(),
		"public, max-age=300"
	);
	assert_eq!(
		resp.headers().get("x-atlas-source").unwrap(),
		SOURCE_COPERNICUS_GLO30
	);
	let etag = resp
		.headers()
		.get(header::ETAG)
		.unwrap()
		.to_str()
		.unwrap()
		.to_owned();
	let body_bytes = resp.bytes().await.unwrap();
	assert_eq!(body_bytes.as_ref(), stored.data.as_slice());

	// Conditional GET returns 304 Not Modified
	let resp_304 = client
		.get(&tile_url)
		.header(header::IF_NONE_MATCH, &etag)
		.send()
		.await
		.unwrap();
	assert_eq!(resp_304.status(), 304);

	assert_gibs_cache(&client, service_addr, &mock_state).await;
}

async fn assert_gibs_cache(
	client: &reqwest::Client,
	service_addr: SocketAddr,
	mock_state: &MockUpstreamState,
) {
	// Pull-through NASA GIBS tile: 1st request MISS (1 upstream hit), 2nd request HIT (still 1 upstream hit!)
	let gibs_url = format!(
		"http://{service_addr}{PREFIX}/gibs/VIIRS_NOAA20_CorrectedReflectance_TrueColor/2023-10-07/0/0/0.jpeg"
	);
	let first = client.get(&gibs_url).send().await.unwrap();
	assert_eq!(first.status(), 200);
	assert_eq!(first.headers().get("x-atlas-cache").unwrap(), "MISS");
	assert_eq!(
		first.headers().get("x-atlas-source").unwrap(),
		SOURCE_NASA_GIBS
	);
	assert_eq!(
		first.headers().get("layer-identifier-actual").unwrap(),
		"VIIRS_NOAA20_CorrectedReflectance_TrueColor_v2.1_STD"
	);
	assert_eq!(
		first.headers().get("layer-time-actual").unwrap(),
		"2023-10-07T00:00:00Z"
	);
	let first_bytes = first.bytes().await.unwrap();
	assert_eq!(mock_state.gibs_hits.load(Ordering::SeqCst), 1);

	let second = client.get(&gibs_url).send().await.unwrap();
	assert_eq!(second.status(), 200);
	assert_eq!(second.headers().get("x-atlas-cache").unwrap(), "HIT");
	assert_eq!(
		second.headers().get(header::CACHE_CONTROL).unwrap(),
		"public, max-age=300"
	);
	let second_bytes = second.bytes().await.unwrap();
	assert_eq!(second_bytes, first_bytes);
	assert_eq!(
		mock_state.gibs_hits.load(Ordering::SeqCst),
		1,
		"second GIBS request must not touch upstream network"
	);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_full_gibs_cache_evicts_old_tiles_instead_of_refusing_new_ones() {
	// The handler keeps sixteen work slots in reserve, so a twenty-tile budget is four tiles of
	// steady cache. Six distinct tiles must all be served; the oldest make room for the newest.
	let temp = tempfile::tempdir().expect("tempdir");
	let (mock_addr, mock_state) = start_mock_upstream(Vec::new()).await;
	let runtime = AtlasRuntime {
		http: test_http(temp.path()),
		overpass_url: format!("http://{mock_addr}/overpass/api/interpreter"),
		copernicus_base_url: format!("http://{mock_addr}/dem"),
		gibs_base_url: format!("http://{mock_addr}/gibs"),
		gibs_cache: GibsCacheBudget {
			tiles: 20,
			..GibsCacheBudget::default()
		},
	};
	let db = test_db().await;
	let service_addr = start_atlas_http(db.clone(), runtime).await;
	let client = reqwest::Client::new();
	let base = format!("http://{service_addr}{PREFIX}");
	let layer = "VIIRS_NOAA20_CorrectedReflectance_TrueColor";
	let address = |row: u32, col: u32| format!("{base}/gibs/{layer}/2023-10-07/1/{row}/{col}.jpeg");
	let addresses: Vec<String> = [(0, 0), (0, 1), (0, 2), (1, 0), (1, 1), (1, 2)]
		.into_iter()
		.map(|(row, col)| address(row, col))
		.collect();

	for url in &addresses {
		let response = client.get(url).send().await.expect("GIBS request");
		assert_eq!(response.status(), StatusCode::OK, "{url}");
		assert_eq!(response.headers()["x-atlas-cache"], "MISS", "{url}");
	}
	assert_eq!(
		mock_state.gibs_hits.load(Ordering::SeqCst),
		addresses.len(),
		"every request should be fetched once"
	);

	let key = |row: u32, col: u32| {
		tile_key(
			&format!("gibs/{layer}"),
			"2023-10-07",
			1,
			i32::try_from(col).unwrap(),
			i32::try_from(row).unwrap(),
		)
	};
	let cached = AtlasTile::query()
		.filter(|tile| tile.source_slug.eq(SOURCE_NASA_GIBS.to_owned()))
		.all(&db)
		.await
		.expect("cached GIBS tiles");
	let stored: Vec<&str> = cached.iter().map(|tile| tile.tile_key.as_str()).collect();
	assert_eq!(stored.len(), 4, "the cache holds its four-tile allowance");
	assert!(
		!stored.contains(&key(0, 0).as_str()),
		"the oldest tile should have made room"
	);
	assert!(
		stored.contains(&key(1, 2).as_str()),
		"the newest tile should be cached"
	);

	// Pull-through tiles share one rolling coverage row per layer instead of one row per tile.
	let coverage = AtlasCoverage::query()
		.filter(|row| row.source_slug.eq(SOURCE_NASA_GIBS.to_owned()))
		.count(&db)
		.await
		.expect("GIBS coverage rows");
	assert_eq!(coverage, 1, "one rolling coverage entry per layer");
}

#[tokio::test]
async fn oversized_tile_rejection_is_retained_for_the_survey_revision() {
	use plumb_atlas::feature_wire::FEATURE_LAYER;
	use plumb_atlas::feature_wire::FEATURE_ZOOM;
	use plumb_atlas::ingest::LAYER_OSM_HISTORY;
	use plumb_atlas::ingest::ensure_builtin_source;

	let temp = tempfile::tempdir().unwrap();
	let (upstream, _) = start_mock_upstream(Vec::new()).await;
	let runtime = AtlasRuntime {
		http: test_http(temp.path()),
		overpass_url: format!("http://{upstream}/overpass/api/interpreter"),
		copernicus_base_url: format!("http://{upstream}/dem"),
		gibs_base_url: format!("http://{upstream}/gibs"),
		gibs_cache: GibsCacheBudget::default(),
	};
	let db = test_db().await;
	let source = ensure_builtin_source(&db, SOURCE_OSM_OVERPASS)
		.await
		.unwrap();
	for _ in 0..49 {
		let day = ts("2020-03-20T00:00:00Z");
		record_coverage(
			&db,
			&source,
			LAYER_OSM_HISTORY,
			starbase_bbox(),
			Some(day),
			Some(day),
			None,
			"complete",
			0,
			None,
		)
		.await
		.unwrap();
	}
	let service = start_atlas_http(db.clone(), runtime).await;
	let (tile, ..) = xyz_for_lat_lon(25.996, -97.157, FEATURE_ZOOM);
	let url = format!(
		"http://{service}{PREFIX}/features/{}/{}/{}",
		tile.z, tile.x, tile.y
	);
	let client = reqwest::Client::new();
	let rejected = || {
		AtlasTile::query()
			.filter(|row| row.layer.eq(FEATURE_LAYER.to_owned()))
			.first(&db)
	};
	let (a, b) = tokio::join!(client.get(&url).send(), client.get(&url).send());
	for response in [a.unwrap(), b.unwrap()] {
		assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
		assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
	}
	let cached = rejected().await.unwrap().unwrap();
	assert_eq!(cached.data, Vec::<u8>::new());
	assert_eq!(
		client.get(url).send().await.unwrap().status(),
		StatusCode::UNPROCESSABLE_ENTITY
	);
	assert_eq!(
		rejected().await.unwrap().unwrap().fetched_at,
		cached.fetched_at
	);
}

#[tokio::test]
async fn dated_photos_publish_atomically_and_are_addressed_by_their_bytes() {
	use leptoskit_db::Json;
	use plumb_atlas::ground_wire::GroundCapture;
	use plumb_atlas::ingest::StoreTileParams;
	use plumb_atlas::ingest::ensure_builtin_source;
	use plumb_atlas::ingest::store_tile;
	use plumb_atlas::schema::NewAtlasGroundPhoto;

	let temp = tempfile::tempdir().unwrap();
	let (upstream, mock) = start_mock_upstream(Vec::new()).await;
	let runtime = AtlasRuntime {
		http: test_http(temp.path()),
		overpass_url: format!("http://{upstream}/overpass/api/interpreter"),
		copernicus_base_url: format!("http://{upstream}/dem"),
		gibs_base_url: format!("http://{upstream}/gibs"),
		gibs_cache: GibsCacheBudget::default(),
	};
	let path = temp.path().join("ground-test.sqlite3");
	let db = Db::connect(&format!("sqlite://{}", path.display()))
		.await
		.unwrap();
	db.migrate(MIGRATIONS).await.unwrap();
	let service = start_atlas_http(db.clone(), runtime).await;
	let client = reqwest::Client::new();
	let base = format!("http://{service}{PREFIX}");
	let acquired = ts("2023-10-12T08:31:34Z");
	let catalogue = format!("{base}/ground/314000/344700/{}", acquired.timestamp());
	let contents = || {
		async {
			let response = client.get(&catalogue).send().await.unwrap();
			assert_eq!(response.headers()[header::CACHE_CONTROL], "no-cache");
			response.json::<Vec<GroundCapture>>().await.unwrap()
		}
	};
	assert_eq!(contents().await, Vec::<GroundCapture>::new());
	let (photo, jpeg) = ground_photo_fixture(acquired);
	let digest = photo.detail.digest.clone();
	let bbox = BBox::new(34.42, 31.35, 34.53, 31.45).unwrap();
	let source = ensure_builtin_source(&db, "sentinel-2").await.unwrap();
	let tx = db.begin().await.unwrap();
	store_tile(
		&tx,
		source.id,
		&source.slug,
		StoreTileParams {
			layer: "ground-jpeg-v1".to_owned(),
			time_key: digest.clone(),
			z: 0,
			x: 0,
			y: 0,
			format: "jpeg".to_owned(),
			content_type: "image/jpeg".to_owned(),
			acquired_at: acquired,
			actual_layer: None,
			actual_time: None,
			data: jpeg.clone(),
		},
	)
	.await
	.unwrap();
	NewAtlasGroundPhoto {
		capture_key: digest.clone(),
		source_id: source.id,
		footprint: bbox.to_geography_polygon(),
		captured_at: acquired,
		manifest: Json(photo.clone()),
	}
	.insert(&tx)
	.await
	.unwrap();
	record_photo_test_coverage(&tx, &source, bbox, acquired).await;
	let image_url = format!("{base}/ground-image/{digest}");
	assert_eq!(contents().await, Vec::<GroundCapture>::new());
	assert_eq!(
		client.get(&image_url).send().await.unwrap().status(),
		StatusCode::NOT_FOUND
	);
	tx.commit().await.unwrap();
	assert_eq!(contents().await, vec![photo]);
	let response = client.get(&image_url).send().await.unwrap();
	assert_eq!(response.headers()[header::CONTENT_TYPE], "image/jpeg");
	assert_eq!(
		response.headers()[header::CACHE_CONTROL],
		"public, max-age=31536000, immutable"
	);
	assert_eq!(response.bytes().await.unwrap().as_ref(), jpeg);
	for bad in [
		"ground/900001/0/0",
		"ground/0/0/future",
		"ground-image/invalid.jpg",
	] {
		let response = client.get(format!("{base}/{bad}")).send().await.unwrap();
		assert_eq!(response.status(), StatusCode::BAD_REQUEST);
		assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
	}
	assert_eq!(mock.gibs_hits.load(Ordering::SeqCst), 0);
	rollback_stored_ground_photos(&db).await;
	assert_eq!(contents().await, Vec::<GroundCapture>::new());
	assert_eq!(
		client.get(&image_url).send().await.unwrap().status(),
		StatusCode::NOT_FOUND
	);
}

async fn rollback_stored_ground_photos(db: &Db) {
	use plumb_atlas::schema::AtlasCoverage;
	db.rollback(MIGRATIONS, 1).await.unwrap();
	assert_eq!(AtlasTile::query().count(db).await.unwrap(), 0);
	let retained_coverage = AtlasCoverage::query().all(db).await.unwrap();
	assert_eq!(retained_coverage.len(), 1);
	assert_eq!(retained_coverage[0].layer, "sentinel-test-other-layer");
	db.migrate(MIGRATIONS).await.unwrap();
}

async fn record_photo_test_coverage(
	tx: &leptoskit_db::Tx,
	source: &plumb_atlas::schema::AtlasSource,
	bbox: BBox,
	acquired: DateTime<Utc>,
) {
	for layer in ["ground-jpeg-v1", "sentinel-test-other-layer"] {
		record_coverage(
			tx,
			source,
			layer,
			bbox,
			Some(acquired),
			Some(acquired),
			Some(acquired),
			"complete",
			1,
			None,
		)
		.await
		.unwrap();
	}
}

fn ground_photo_fixture(
	acquired: DateTime<Utc>,
) -> (plumb_atlas::ground_wire::GroundCapture, Vec<u8>) {
	use plumb_atlas::ground_wire::GroundCapture;
	use plumb_atlas::ground_wire::GroundImage;
	use sha2::Digest;
	use sha2::Sha256;

	let mut jpeg = Vec::new();
	image::codecs::jpeg::JpegEncoder::new(&mut jpeg)
		.encode(&[22, 33, 44], 1, 1, image::ExtendedColorType::Rgb8)
		.unwrap();
	let digest = hex::encode(Sha256::digest(&jpeg));
	let image = GroundImage {
		digest,
		bounds: [34.42, 31.35, 34.53, 31.45],
		size: [1, 1],
		bytes: jpeg.len() as u32,
		metres_per_pixel: 10.0,
	};
	let photo = GroundCapture {
		scene: "recorded-cutout".to_owned(),
		source: "Sentinel-2 MSI".to_owned(),
		licence: "Copernicus Sentinel Data Legal Notice".to_owned(),
		credit: "Contains modified Copernicus Sentinel data 2023".to_owned(),
		captured: acquired.timestamp(),
		date_only: false,
		capture_through: None,
		native_metres: 10.0,
		cloud_percent: Some(2.0),
		overview_cloud_percent: None,
		detail: image,
		overview: None,
	};
	(photo, jpeg)
}
