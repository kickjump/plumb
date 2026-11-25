//! Ingestion, idempotent storage, coverage ledger bookkeeping, and pull-through
//! caching for world events (`atlas_events`) and news items (`atlas_news_items`).

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::HashMap;
use std::str::FromStr;
use std::sync::Mutex;
use std::sync::OnceLock;

use chrono::DateTime;
use chrono::Utc;
use leptoskit_db::Connection;
use leptoskit_db::Db;
use leptoskit_db::Id;
use leptoskit_db::Json;
use leptoskit_db::Read;
use leptoskit_db::geo::Geography;
use leptoskit_db::geo::Point;
use sha2::Digest;
use sha2::Sha256;

use crate::eonet::DEFAULT_EONET_URL;
use crate::eonet::SOURCE_NASA_EONET;
use crate::eonet::build_eonet_query_url;
use crate::eonet::eonet_source_record;
use crate::eonet::parse_eonet_json;
use crate::events::CoverageStatus;
use crate::events::EventCollectSummary;
use crate::events::EventKind;
use crate::events::EventRecord;
use crate::events::MAX_NEWS_EXCERPT_CHARS;
use crate::events::NEWS_CACHE_MAX_ITEMS;
use crate::events::NEWS_MAX_RESPONSE_BYTES;
use crate::events::NEWS_PULL_THROUGH_MAX_ITEMS_PER_CALL;
use crate::events::NEWS_QUERY_MAX_CHARS;
use crate::events::NEWS_REFETCH_COOLDOWN_SECS;
use crate::events::NewsCollectSummary;
use crate::events::NewsItemRecord;
use crate::events::TimePrecision;
pub use crate::events::UpsertNewsItemParams;
use crate::events::WindowCoverage;
use crate::events::evaluate_window_coverage;
use crate::events::normalize_news_title_for_publisher;
use crate::events::normalize_publisher;
use crate::events::normalize_query_key;
use crate::events::truncate_chars;
use crate::events::world_bbox;
use crate::gdelt::DEFAULT_GDELT_URL;
use crate::gdelt::GDELT_MAX_RECORDS;
use crate::gdelt::GdeltSlice;
use crate::gdelt::ParsedGdeltArticle;
use crate::gdelt::SOURCE_GDELT_DOC;
use crate::gdelt::build_gdelt_artlist_url;
use crate::gdelt::gdelt_source_record;
use crate::gdelt::parse_gdelt_artlist_json;
use crate::gdelt::plan_gdelt_day_slices;
use crate::gdelt::split_slice_in_half;
use crate::http_client::PoliteHttpClient;
use crate::ingest::ensure_builtin_source;
use crate::ingest::record_coverage;
use crate::schema::AtlasCoverage;
use crate::schema::AtlasEvent;
use crate::schema::AtlasNewsItem;
use crate::schema::AtlasSource;
use crate::schema::NewAtlasEvent;
use crate::schema::NewAtlasNewsItem;
use crate::types::BBox;
use crate::types::CoverageEntry;
use crate::types::SourceRecord;
use crate::usgs::DEFAULT_USGS_URL;
use crate::usgs::SOURCE_USGS_EARTHQUAKES;
use crate::usgs::USGS_MAX_PAGE_LIMIT;
use crate::usgs::UsgsRadiusFilter;
use crate::usgs::build_usgs_query_url;
use crate::usgs::parse_usgs_geojson;
use crate::usgs::usgs_source_record;
use crate::wikipedia::DEFAULT_WIKIPEDIA_API_URL;
use crate::wikipedia::SOURCE_WIKIPEDIA_CURRENT_EVENTS;
use crate::wikipedia::WikiPlaceCoord;
use crate::wikipedia::attach_coordinates;
use crate::wikipedia::build_coordinates_batch_url;
use crate::wikipedia::build_wikitext_batch_url;
use crate::wikipedia::chunk_titles;
use crate::wikipedia::collect_candidate_place_titles;
use crate::wikipedia::dates_in_window;
use crate::wikipedia::parse_coordinates_batch_response;
use crate::wikipedia::parse_portal_day_wikitext;
use crate::wikipedia::parse_wikitext_batch_response;
use crate::wikipedia::portal_page_title;
use crate::wikipedia::wikipedia_source_record;

/// Coverage layer prefix for all event collections.
pub const LAYER_EVENTS_PREFIX: &str = "events/";

/// Coverage layer for unfiltered USGS earthquake collections.
pub const LAYER_EVENTS_USGS: &str = "events/usgs-earthquakes";

/// Coverage layer for NASA EONET natural event collections.
pub const LAYER_EVENTS_EONET: &str = "events/nasa-eonet";

/// Coverage layer for Wikipedia Current Events collections.
pub const LAYER_EVENTS_WIKIPEDIA: &str = "events/wikipedia-current-events";

/// Coverage layer prefix for GDELT news query collections.
pub const LAYER_NEWS_GDELT_PREFIX: &str = "news/gdelt:";

/// Runtime endpoints and HTTP client for event and news source adapters.
#[derive(Clone)]
pub struct ContextRuntime {
	/// Shared polite, disk-cached HTTP client.
	pub http: PoliteHttpClient,
	/// GDELT DOC 2.0 API endpoint URL.
	pub gdelt_url: String,
	/// USGS FDSNWS earthquake query URL.
	pub usgs_url: String,
	/// NASA EONET v3 events endpoint URL.
	pub eonet_url: String,
	/// English Wikipedia `MediaWiki` Action API URL.
	pub wikipedia_api_url: String,
}

impl ContextRuntime {
	/// Creates a runtime pointing at the public upstream endpoints (with optional
	/// `PLUMB_ATLAS_*_URL` environment overrides) and the default disk cache.
	///
	/// # Errors
	///
	/// Returns an error if the polite HTTP client cannot be initialized.
	pub fn new_default() -> Result<Self, String> {
		let http = PoliteHttpClient::with_defaults().map_err(|e| e.to_string())?;
		Ok(Self::from_http(http))
	}

	/// Creates a runtime reusing an existing [`PoliteHttpClient`].
	pub fn from_http(http: PoliteHttpClient) -> Self {
		Self {
			http,
			gdelt_url: std::env::var("PLUMB_ATLAS_GDELT_URL")
				.unwrap_or_else(|_| DEFAULT_GDELT_URL.to_owned()),
			usgs_url: std::env::var("PLUMB_ATLAS_USGS_URL")
				.unwrap_or_else(|_| DEFAULT_USGS_URL.to_owned()),
			eonet_url: std::env::var("PLUMB_ATLAS_EONET_URL")
				.unwrap_or_else(|_| DEFAULT_EONET_URL.to_owned()),
			wikipedia_api_url: std::env::var("PLUMB_ATLAS_WIKIPEDIA_API_URL")
				.unwrap_or_else(|_| DEFAULT_WIKIPEDIA_API_URL.to_owned()),
		}
	}
}

static CONTEXT_TEST_RUNTIMES: OnceLock<Mutex<HashMap<String, ContextRuntime>>> = OnceLock::new();

/// Registers an in-process [`ContextRuntime`] under a key for background-job and action tests.
pub fn register_context_runtime(key: impl Into<String>, runtime: ContextRuntime) {
	let map = CONTEXT_TEST_RUNTIMES.get_or_init(|| Mutex::new(HashMap::new()));
	map.lock()
		.unwrap_or_else(std::sync::PoisonError::into_inner)
		.insert(key.into(), runtime);
}

/// Looks up a previously registered [`ContextRuntime`] by key.
pub fn lookup_context_runtime(key: &str) -> Option<ContextRuntime> {
	let map = CONTEXT_TEST_RUNTIMES.get_or_init(|| Mutex::new(HashMap::new()));
	map.lock()
		.unwrap_or_else(std::sync::PoisonError::into_inner)
		.get(key)
		.cloned()
}

/// Built-in source catalogue entries for events and news adapters.
pub fn context_builtin_sources() -> Vec<SourceRecord> {
	vec![
		gdelt_source_record(),
		wikipedia_source_record(),
		usgs_source_record(),
		eonet_source_record(),
	]
}

/// Returns the deterministic `event_key` for idempotent upserts into `atlas_events`.
pub fn event_key(source_slug: &str, source_event_id: &str) -> String {
	truncate_chars(&format!("{source_slug}|{source_event_id}"), 255)
}

/// Returns the deterministic `item_key` for idempotent upserts into `atlas_news_items`.
pub fn news_item_key(source_slug: &str, query_key: &str, url: &str) -> String {
	let hash = hex::encode(Sha256::digest(url.as_bytes()));
	let short_query = truncate_chars(query_key, 100);
	format!("{source_slug}|{short_query}|{}", &hash[..32])
}

/// Returns the coverage ledger layer string for a GDELT news query.
pub fn news_coverage_layer(query: &str) -> String {
	let norm = normalize_query_key(query);
	truncate_chars(&format!("{LAYER_NEWS_GDELT_PREFIX}{norm}"), 160)
}

/// Returns the coverage ledger layer string for a USGS earthquake collection.
pub fn usgs_coverage_layer(min_magnitude: Option<f64>) -> String {
	match min_magnitude {
		Some(mag) => format!("{LAYER_EVENTS_USGS}:min_mag={mag:.1}"),
		None => LAYER_EVENTS_USGS.to_owned(),
	}
}

/// Conservative WGS 84 bounding box enclosing a search circle around `(lat, lon)`.
pub fn bbox_for_radius_km(lat: f64, lon: f64, radius_km: f64) -> BBox {
	let dlat = (radius_km / 110.574).min(90.0);
	let south = (lat - dlat).max(-90.0);
	let north = (lat + dlat).min(90.0);

	if south <= -89.9 || north >= 89.9 {
		return BBox {
			west: -180.0,
			south,
			east: 180.0,
			north,
		};
	}

	let max_abs_lat = south.abs().max(north.abs()).to_radians();
	let cos_lat = max_abs_lat.cos().max(1e-6);
	let dlon = radius_km / (111.320 * cos_lat);

	if dlon >= 180.0 || lon - dlon < -180.0 || lon + dlon > 180.0 {
		return BBox {
			west: -180.0,
			south,
			east: 180.0,
			north,
		};
	}

	BBox {
		west: (lon - dlon).max(-180.0),
		south,
		east: (lon + dlon).min(180.0),
		north,
	}
}

/// Parameters for upserting one event into `atlas_events`.
#[derive(Clone, Debug)]
pub struct UpsertEventParams {
	/// Source's own event identifier.
	pub source_event_id: String,
	/// Event kind.
	pub kind: EventKind,
	/// Event title.
	pub title: String,
	/// Short summary.
	pub summary: String,
	/// Occurrence timestamp (UTC).
	pub occurred_at: DateTime<Utc>,
	/// Timestamp precision.
	pub time_precision: TimePrecision,
	/// Optional WGS 84 point.
	pub location: Option<Geography<Point>>,
	/// Optional place label.
	pub place_label: Option<String>,
	/// Optional country name or ISO code.
	pub country: Option<String>,
	/// Optional reference URL.
	pub url: Option<String>,
	/// Optional numeric magnitude.
	pub magnitude: Option<f64>,
	/// Optional unit for `magnitude`.
	pub magnitude_unit: Option<String>,
	/// Fetch timestamp.
	pub fetched_at: DateTime<Utc>,
}

/// Inserts or updates a single event idempotently in `atlas_events`.
///
/// # Errors
///
/// Returns a database error if the upsert fails.
pub async fn upsert_event(
	conn: &impl Connection,
	source_id: Id<AtlasSource>,
	source_slug: &str,
	params: UpsertEventParams,
) -> leptoskit_db::Result<()> {
	let key = event_key(source_slug, &params.source_event_id);

	NewAtlasEvent {
		event_key: key,
		source_id,
		source_slug: source_slug.to_owned(),
		source_event_id: truncate_chars(&params.source_event_id, 160),
		kind: params.kind.as_str().to_owned(),
		title: truncate_chars(&params.title, 400),
		summary: truncate_chars(&params.summary, 1200),
		occurred_at: params.occurred_at,
		time_precision: params.time_precision.as_str().to_owned(),
		location: params.location,
		place_label: params.place_label.map(|s| truncate_chars(&s, 300)),
		country: params.country.map(|s| truncate_chars(&s, 120)),
		url: params.url.map(|s| truncate_chars(&s, 1000)),
		magnitude: params.magnitude.filter(|m| m.is_finite()),
		magnitude_unit: params.magnitude_unit.map(|s| truncate_chars(&s, 32)),
		fetched_at: params.fetched_at,
	}
	.upsert(conn, |row| row.event_key)
	.await?;
	Ok(())
}

/// Inserts or updates a single news item idempotently in `atlas_news_items`.
///
/// # Errors
///
/// Returns a database error if the upsert fails.
pub async fn upsert_news_item(
	conn: &impl Connection,
	source_id: Id<AtlasSource>,
	source_slug: &str,
	query_key: &str,
	params: UpsertNewsItemParams,
) -> leptoskit_db::Result<()> {
	let publisher = normalize_publisher(&params.publisher);
	let publisher = if publisher.is_empty() {
		"unknown".to_owned()
	} else {
		truncate_chars(&publisher, 200)
	};
	let title = truncate_chars(&params.title, 600);
	let normalized_title = truncate_chars(
		&normalize_news_title_for_publisher(&title, Some(&publisher)),
		600,
	);
	let url = truncate_chars(&params.url, 1200);
	let key = news_item_key(source_slug, query_key, &url);
	let excerpt = params
		.excerpt
		.as_deref()
		.map(|s| truncate_chars(s, MAX_NEWS_EXCERPT_CHARS))
		.filter(|s| !s.is_empty());

	NewAtlasNewsItem {
		item_key: key,
		source_id,
		source_slug: source_slug.to_owned(),
		query_key: truncate_chars(query_key, 200),
		url,
		title,
		normalized_title,
		excerpt,
		publisher,
		publisher_country: params.publisher_country.map(|s| truncate_chars(&s, 120)),
		language: params.language.map(|s| truncate_chars(&s, 80)),
		published_at: params.published_at,
		first_seen_at: params.first_seen_at,
		mentioned_places: Json(params.mentioned_places),
		fetched_at: params.fetched_at,
	}
	.upsert(conn, |row| row.item_key)
	.await?;
	Ok(())
}

/// Converts a database [`AtlasEvent`] row into a client-safe [`EventRecord`].
///
/// # Errors
///
/// Returns an error if stored enum strings are unrecognized.
pub fn event_row_to_record(row: AtlasEvent) -> Result<EventRecord, String> {
	let kind = EventKind::from_str(&row.kind)?;
	let time_precision = TimePrecision::from_str(&row.time_precision)?;
	let (lat, lon) = match row.location {
		Some(Geography(pt)) => (Some(pt.y()), Some(pt.x())),
		None => (None, None),
	};

	Ok(EventRecord {
		source_slug: row.source_slug,
		source_event_id: row.source_event_id,
		kind,
		title: row.title,
		summary: row.summary,
		occurred_at: row.occurred_at,
		time_precision,
		lat,
		lon,
		place_label: row.place_label,
		country: row.country,
		url: row.url,
		magnitude: row.magnitude,
		magnitude_unit: row.magnitude_unit,
		fetched_at: row.fetched_at,
	})
}

/// Converts a database [`AtlasNewsItem`] row into a client-safe [`NewsItemRecord`].
pub fn news_row_to_record(row: AtlasNewsItem) -> NewsItemRecord {
	NewsItemRecord {
		source_slug: row.source_slug,
		query_key: row.query_key,
		url: row.url,
		title: row.title,
		normalized_title: row.normalized_title,
		excerpt: row.excerpt,
		publisher: row.publisher,
		publisher_country: row.publisher_country,
		language: row.language,
		published_at: row.published_at,
		first_seen_at: row.first_seen_at,
		mentioned_places: row.mentioned_places.0,
		fetched_at: row.fetched_at,
	}
}

/// Converts an [`AtlasCoverage`] database row into a public [`CoverageEntry`].
pub fn coverage_row_to_entry(row: AtlasCoverage) -> CoverageEntry {
	CoverageEntry {
		source_slug: row.source_slug,
		layer: row.layer,
		bbox: BBox {
			west: row.west,
			south: row.south,
			east: row.east,
			north: row.north,
		},
		time_start: row.time_start,
		time_end: row.time_end,
		earliest_data_at: row.earliest_data_at,
		collected_at: row.collected_at,
		status: row.status,
		items_ingested: row.items_ingested,
		notes: row.notes,
	}
}

/// Evaluates event coverage for `[from, to]`, optionally narrowed to a location,
/// source filter, and minimum magnitude.
///
/// # Errors
///
/// Returns an error if the coverage query fails.
pub async fn evaluate_events_coverage(
	db: &impl Read,
	from: DateTime<Utc>,
	to: DateTime<Utc>,
	point: Option<(f64, f64)>,
	source_filter: Option<&str>,
	min_magnitude: Option<f64>,
	matched_item_count: usize,
) -> Result<WindowCoverage, String> {
	let rows = AtlasCoverage::query()
		.order_by(|row| row.collected_at.desc())
		.all(db)
		.await
		.map_err(|e| format!("failed to query event coverage: {e}"))?;

	let mut matching = Vec::new();

	for row in rows {
		if !row.layer.starts_with(LAYER_EVENTS_PREFIX) {
			continue;
		}
		if let Some(src) = source_filter
			&& row.source_slug != src
		{
			continue;
		}
		if let Some((lat, lon)) = point
			&& !(row.west <= lon && row.east >= lon && row.south <= lat && row.north >= lat)
		{
			continue;
		}
		// Ensure magnitude-filtered USGS collections do not falsely claim unfiltered coverage.
		if let Some(min_mag_str) = row.layer.strip_prefix("events/usgs-earthquakes:min_mag=") {
			let Ok(collected_min) = min_mag_str.parse::<f64>() else {
				continue;
			};
			match min_magnitude {
				Some(requested_min) if collected_min <= requested_min + 1e-6 => {}
				_ => continue,
			}
		}

		matching.push(coverage_row_to_entry(row));
	}

	Ok(evaluate_window_coverage(
		from,
		to,
		matching,
		matched_item_count,
	))
}

/// Evaluates news coverage for `(query, from, to)`.
///
/// # Errors
///
/// Returns an error if the coverage query fails.
pub async fn evaluate_news_coverage(
	db: &impl Read,
	query: &str,
	from: DateTime<Utc>,
	to: DateTime<Utc>,
	matched_item_count: usize,
) -> Result<WindowCoverage, String> {
	let layer = news_coverage_layer(query);
	let rows = AtlasCoverage::query()
		.filter(|row| row.layer.eq(layer.clone()))
		.order_by(|row| row.collected_at.desc())
		.all(db)
		.await
		.map_err(|e| format!("failed to query news coverage: {e}"))?;

	let entries: Vec<CoverageEntry> = rows.into_iter().map(coverage_row_to_entry).collect();
	Ok(evaluate_window_coverage(
		from,
		to,
		entries,
		matched_item_count,
	))
}

/// Validates and normalizes a user-supplied news query string before touching
/// the database or upstream network.
///
/// # Errors
///
/// Returns an error if the query is empty, exceeds [`NEWS_QUERY_MAX_CHARS`], or
/// contains control characters.
pub fn validate_news_query(raw: &str) -> Result<String, String> {
	if raw.chars().any(char::is_control) {
		return Err("`query` must not contain control characters".to_owned());
	}
	let key = normalize_query_key(raw);
	if key.is_empty() {
		return Err("`query` must not be empty".to_owned());
	}
	if key.chars().count() > NEWS_QUERY_MAX_CHARS {
		return Err(format!(
			"`query` must be at most {NEWS_QUERY_MAX_CHARS} characters"
		));
	}
	Ok(key)
}

/// Checks database capacity and per-query re-fetch cooldown before an anonymous
/// pull-through news fetch may contact upstream.
///
/// # Errors
///
/// Returns an error if the stored news cache is at capacity or the same
/// normalized query was fetched within [`NEWS_REFETCH_COOLDOWN_SECS`].
pub async fn check_news_pull_through_guard(db: &impl Read, query_key: &str) -> Result<(), String> {
	let stored_items = AtlasNewsItem::query()
		.count(db)
		.await
		.map_err(|e| format!("failed to count stored news items: {e}"))?;
	if stored_items >= NEWS_CACHE_MAX_ITEMS {
		return Err(format!(
			"atlas news cache is full (limit {NEWS_CACHE_MAX_ITEMS} items)"
		));
	}

	let layer = news_coverage_layer(query_key);
	if let Some(latest) = AtlasCoverage::query()
		.filter(|row| row.layer.eq(layer))
		.order_by(|row| row.collected_at.desc())
		.first(db)
		.await
		.map_err(|e| format!("failed to check news cooldown: {e}"))?
	{
		let elapsed_secs = (Utc::now() - latest.collected_at).num_seconds();
		if (0..NEWS_REFETCH_COOLDOWN_SECS).contains(&elapsed_secs) {
			let remaining = NEWS_REFETCH_COOLDOWN_SECS - elapsed_secs;
			return Err(format!(
				"news query `{query_key}` was fetched recently; wait {remaining}s before fetching an uncollected window"
			));
		}
	}

	Ok(())
}

/// Collects earthquakes from USGS FDSNWS for `[from, to]` (with optional
/// `min_magnitude` and `area` filter), then publishes all events and the
/// completed coverage record atomically in one transaction.
///
/// # Errors
///
/// Returns an error on HTTP, JSON parse, or database failure.
pub async fn ingest_usgs_events(
	db: &Db,
	runtime: &ContextRuntime,
	from: DateTime<Utc>,
	to: DateTime<Utc>,
	min_magnitude: Option<f64>,
	area: Option<UsgsRadiusFilter>,
) -> Result<u64, String> {
	let mut offset = 1_u32;
	let mut batches: Vec<(Vec<crate::usgs::ParsedUsgsEvent>, DateTime<Utc>)> = Vec::new();
	let mut earliest: Option<DateTime<Utc>> = None;

	loop {
		let url = build_usgs_query_url(
			&runtime.usgs_url,
			from,
			to,
			min_magnitude,
			area,
			USGS_MAX_PAGE_LIMIT,
			offset,
		)?;
		let resp = runtime
			.http
			.get_cached(&url)
			.await
			.map_err(|e| format!("USGS request failed: {e}"))?;
		let parsed = parse_usgs_geojson(&resp.body)?;
		let page_len = parsed.len();

		for ev in &parsed {
			earliest = Some(earliest.map_or(ev.occurred_at, |p| p.min(ev.occurred_at)));
		}
		batches.push((parsed, resp.fetched_at));

		if page_len < USGS_MAX_PAGE_LIMIT as usize {
			break;
		}
		offset = offset.saturating_add(USGS_MAX_PAGE_LIMIT);
	}

	let source = ensure_builtin_source(db, SOURCE_USGS_EARTHQUAKES).await?;
	let tx = db.begin().await.map_err(|e| e.to_string())?;
	let mut total_written = 0_u64;

	for (parsed, fetched_at) in batches {
		for ev in parsed {
			upsert_event(
				&tx,
				source.id,
				&source.slug,
				UpsertEventParams {
					source_event_id: ev.source_event_id,
					kind: ev.kind,
					title: ev.title,
					summary: ev.summary,
					occurred_at: ev.occurred_at,
					time_precision: ev.time_precision,
					location: ev.location,
					place_label: ev.place_label,
					country: ev.country,
					url: ev.url,
					magnitude: ev.magnitude,
					magnitude_unit: ev.magnitude_unit,
					fetched_at,
				},
			)
			.await
			.map_err(|e| format!("failed to store USGS events: {e}"))?;
			total_written += 1;
		}
	}

	let bbox = area.map_or_else(world_bbox, |a| {
		bbox_for_radius_km(a.lat, a.lon, a.radius_km)
	});
	let layer = usgs_coverage_layer(min_magnitude);
	let note = usgs_coverage_note(min_magnitude, area, total_written);

	record_coverage(
		&tx,
		&source,
		&layer,
		bbox,
		Some(from),
		Some(to),
		earliest,
		"complete",
		total_written as i64,
		Some(note),
	)
	.await?;

	tx.commit().await.map_err(|e| e.to_string())?;
	Ok(total_written)
}

fn usgs_coverage_note(
	min_magnitude: Option<f64>,
	area: Option<UsgsRadiusFilter>,
	total_written: u64,
) -> String {
	match (min_magnitude, area) {
		(Some(m), Some(a)) => {
			format!(
				"USGS earthquakes (M >= {m:.1}) within {:.0} km of ({:.2}, {:.2}); {total_written} stored.",
				a.radius_km, a.lat, a.lon
			)
		}
		(Some(m), None) => {
			format!("USGS earthquakes worldwide (M >= {m:.1}); {total_written} stored.")
		}
		(None, Some(a)) => {
			format!(
				"USGS earthquakes within {:.0} km of ({:.2}, {:.2}); {total_written} stored.",
				a.radius_km, a.lat, a.lon
			)
		}
		(None, None) => format!("USGS earthquakes worldwide; {total_written} stored."),
	}
}

/// Collects natural events from NASA EONET v3 for `[from, to]`, then publishes
/// all events and the completed coverage record atomically in one transaction.
///
/// # Errors
///
/// Returns an error on HTTP, JSON parse, or database failure.
pub async fn ingest_eonet_events(
	db: &Db,
	runtime: &ContextRuntime,
	from: DateTime<Utc>,
	to: DateTime<Utc>,
) -> Result<u64, String> {
	let url = build_eonet_query_url(&runtime.eonet_url, from, to, 1_000)?;
	let resp = runtime
		.http
		.get_cached(&url)
		.await
		.map_err(|e| format!("NASA EONET request failed: {e}"))?;
	let parsed = parse_eonet_json(&resp.body, from, to)?;
	let fetched_at = resp.fetched_at;
	let earliest = parsed.iter().map(|e| e.occurred_at).min();

	let source = ensure_builtin_source(db, SOURCE_NASA_EONET).await?;
	let tx = db.begin().await.map_err(|e| e.to_string())?;
	let mut written = 0_u64;

	for ev in parsed {
		upsert_event(
			&tx,
			source.id,
			&source.slug,
			UpsertEventParams {
				source_event_id: ev.source_event_id,
				kind: ev.kind,
				title: ev.title,
				summary: ev.summary,
				occurred_at: ev.occurred_at,
				time_precision: ev.time_precision,
				location: ev.location,
				place_label: ev.place_label,
				country: None,
				url: ev.url,
				magnitude: ev.magnitude,
				magnitude_unit: ev.magnitude_unit,
				fetched_at,
			},
		)
		.await
		.map_err(|e| format!("failed to store EONET events: {e}"))?;
		written += 1;
	}

	record_coverage(
		&tx,
		&source,
		LAYER_EVENTS_EONET,
		world_bbox(),
		Some(from),
		Some(to),
		earliest,
		"complete",
		written as i64,
		Some(format!(
			"NASA EONET v3 natural events worldwide; {written} stored."
		)),
	)
	.await?;

	tx.commit().await.map_err(|e| e.to_string())?;
	Ok(written)
}

/// Collects curated world events from Wikipedia's Current Events portal for
/// `[from, to]`, resolves place coordinates in batches via `MediaWiki` `GeoData`,
/// stores them idempotently, and updates the coverage ledger.
///
/// # Errors
///
/// Returns an error on HTTP, JSON parse, or database failure.
pub async fn ingest_wikipedia_events(
	db: &Db,
	runtime: &ContextRuntime,
	from: DateTime<Utc>,
	to: DateTime<Utc>,
) -> Result<u64, String> {
	let source = ensure_builtin_source(db, SOURCE_WIKIPEDIA_CURRENT_EVENTS).await?;
	let days = dates_in_window(from, to);
	let mut all_events = Vec::new();
	let mut latest_fetch = Utc::now();

	for day_chunk in days.chunks(crate::wikipedia::WIKIPEDIA_BATCH_SIZE) {
		let titles: Vec<String> = day_chunk.iter().map(|&d| portal_page_title(d)).collect();
		let url = build_wikitext_batch_url(&runtime.wikipedia_api_url, &titles)?;
		let resp = runtime
			.http
			.get_cached(&url)
			.await
			.map_err(|e| format!("Wikipedia portal request failed: {e}"))?;
		latest_fetch = resp.fetched_at;
		let pages = parse_wikitext_batch_response(&resp.body, day_chunk)?;

		for (date, wikitext) in pages {
			all_events.extend(parse_portal_day_wikitext(date, &wikitext));
		}
	}

	// Batch-resolve coordinates for all linked Wikipedia place titles.
	let place_titles = collect_candidate_place_titles(&all_events);
	let mut coords: HashMap<String, WikiPlaceCoord> = HashMap::new();

	for title_chunk in chunk_titles(&place_titles) {
		let url = build_coordinates_batch_url(&runtime.wikipedia_api_url, &title_chunk)?;
		let resp = runtime
			.http
			.get_cached(&url)
			.await
			.map_err(|e| format!("Wikipedia coordinates request failed: {e}"))?;
		let parsed_coords = parse_coordinates_batch_response(&resp.body)?;
		coords.extend(parsed_coords);
	}

	attach_coordinates(&mut all_events, &coords);

	let located_count = all_events.iter().filter(|e| e.location.is_some()).count();
	let earliest = all_events.iter().map(|e| e.occurred_at).min();
	let tx = db.begin().await.map_err(|e| e.to_string())?;
	let mut written = 0_u64;

	for ev in all_events {
		upsert_event(
			&tx,
			source.id,
			&source.slug,
			UpsertEventParams {
				source_event_id: ev.source_event_id,
				kind: ev.kind,
				title: ev.title,
				summary: ev.summary,
				occurred_at: ev.occurred_at,
				time_precision: ev.time_precision,
				location: ev.location,
				place_label: ev.place_label,
				country: ev.country,
				url: ev.url,
				magnitude: None,
				magnitude_unit: None,
				fetched_at: latest_fetch,
			},
		)
		.await
		.map_err(|e| format!("failed to store Wikipedia events: {e}"))?;
		written += 1;
	}

	record_coverage(
		&tx,
		&source,
		LAYER_EVENTS_WIKIPEDIA,
		world_bbox(),
		Some(from),
		Some(to),
		earliest,
		"complete",
		written as i64,
		Some(format!(
			"Wikipedia Portal:Current events (CC BY-SA 4.0) across {} day(s); {written} events stored ({located_count} geocoded via Wikipedia GeoData).",
			days.len(),
		)),
	)
	.await?;

	tx.commit().await.map_err(|e| e.to_string())?;
	Ok(written)
}

/// Default list of event source slugs collected when no explicit subset is passed.
pub const ALL_EVENT_SOURCES: [&str; 3] = [
	SOURCE_USGS_EARTHQUAKES,
	SOURCE_NASA_EONET,
	SOURCE_WIKIPEDIA_CURRENT_EVENTS,
];

/// Normalizes a user-supplied source name (e.g. `"usgs"`, `"eonet"`, `"wikipedia"`)
/// into its canonical source slug.
///
/// # Errors
///
/// Returns an error if the source name is unknown.
pub fn resolve_event_source_slug(name: &str) -> Result<&'static str, String> {
	match name.trim().to_ascii_lowercase().as_str() {
		"usgs" | SOURCE_USGS_EARTHQUAKES => Ok(SOURCE_USGS_EARTHQUAKES),
		"eonet" | SOURCE_NASA_EONET => Ok(SOURCE_NASA_EONET),
		"wikipedia" | "wiki" | SOURCE_WIKIPEDIA_CURRENT_EVENTS => {
			Ok(SOURCE_WIKIPEDIA_CURRENT_EVENTS)
		}
		other => {
			Err(format!(
				"unknown event source `{other}`; expected one of `usgs`, `eonet`, `wikipedia`"
			))
		}
	}
}

/// Collects events across the requested sources (defaults to USGS, EONET, and
/// Wikipedia Current Events) for `[from, to]`.
///
/// # Errors
///
/// Returns an error if any requested source fails to fetch or store.
pub async fn ingest_events_window(
	db: &Db,
	runtime: &ContextRuntime,
	from: DateTime<Utc>,
	to: DateTime<Utc>,
	area: Option<UsgsRadiusFilter>,
	min_magnitude: Option<f64>,
	sources: Option<&[String]>,
) -> Result<EventCollectSummary, String> {
	if to < from {
		return Err("`to` must not precede `from`".to_owned());
	}

	let slugs: Vec<&'static str> = match sources {
		Some(list) if !list.is_empty() => {
			let mut resolved = Vec::with_capacity(list.len());
			for raw in list {
				let slug = resolve_event_source_slug(raw)?;
				if !resolved.contains(&slug) {
					resolved.push(slug);
				}
			}
			resolved
		}
		_ => ALL_EVENT_SOURCES.to_vec(),
	};

	let mut by_source = BTreeMap::new();
	let mut total = 0_u64;

	for slug in &slugs {
		let written = match *slug {
			SOURCE_USGS_EARTHQUAKES => {
				ingest_usgs_events(db, runtime, from, to, min_magnitude, area).await?
			}
			SOURCE_NASA_EONET => ingest_eonet_events(db, runtime, from, to).await?,
			SOURCE_WIKIPEDIA_CURRENT_EVENTS => {
				ingest_wikipedia_events(db, runtime, from, to).await?
			}
			_ => 0,
		};
		by_source.insert((*slug).to_owned(), written);
		total += written;
	}

	Ok(EventCollectSummary {
		events_written: total,
		by_source,
		steps_executed: slugs.len(),
	})
}

/// Fetches one GDELT DOC 2.0 slice (and splits it once into two halves if the
/// slice saturates at 250 records and `max_pages` permits), returning
/// deduplicated articles, fetch timestamp, and upstream page count.
///
/// # Errors
///
/// Returns an error if any GDELT HTTP request exceeds [`NEWS_MAX_RESPONSE_BYTES`]
/// or fails, or if JSON decoding fails.
pub async fn fetch_gdelt_slice_articles_bounded(
	runtime: &ContextRuntime,
	query: &str,
	slice: GdeltSlice,
	max_pages: Option<usize>,
) -> Result<(Vec<ParsedGdeltArticle>, DateTime<Utc>, usize), String> {
	if max_pages == Some(0) {
		return Ok((Vec::new(), Utc::now(), 0));
	}

	let url = build_gdelt_artlist_url(
		&runtime.gdelt_url,
		query,
		slice.start,
		slice.end,
		GDELT_MAX_RECORDS,
	)?;
	let resp = runtime
		.http
		.get_cached_bounded(&url, NEWS_MAX_RESPONSE_BYTES)
		.await
		.map_err(|e| format!("GDELT request failed: {e}"))?;
	let mut articles = parse_gdelt_artlist_json(&resp.body)?;
	let mut fetches = 1_usize;
	let mut fetched_at = resp.fetched_at;

	let can_split = max_pages.is_none_or(|budget| budget.saturating_sub(fetches) >= 2);
	// If a full day saturated at 250 records, split once into 12-hour halves for better recall.
	if can_split
		&& articles.len() >= GDELT_MAX_RECORDS as usize
		&& let Some((left, right)) = split_slice_in_half(slice)
	{
		let mut seen_urls: BTreeSet<String> = articles.iter().map(|a| a.url.clone()).collect();
		for half in [left, right] {
			let half_url = build_gdelt_artlist_url(
				&runtime.gdelt_url,
				query,
				half.start,
				half.end,
				GDELT_MAX_RECORDS,
			)?;
			if let Ok(half_resp) = runtime
				.http
				.get_cached_bounded(&half_url, NEWS_MAX_RESPONSE_BYTES)
				.await
			{
				fetches += 1;
				fetched_at = half_resp.fetched_at;
				if let Ok(half_articles) = parse_gdelt_artlist_json(&half_resp.body) {
					for art in half_articles {
						if seen_urls.insert(art.url.clone()) {
							articles.push(art);
						}
					}
				}
			}
		}
	}

	Ok((articles, fetched_at, fetches))
}

/// Fetches one GDELT DOC 2.0 slice without an extra page cap.
///
/// # Errors
///
/// Returns an error if any GDELT HTTP request or JSON decode fails.
pub async fn fetch_gdelt_slice_articles(
	runtime: &ContextRuntime,
	query: &str,
	slice: GdeltSlice,
) -> Result<(Vec<ParsedGdeltArticle>, DateTime<Utc>, usize), String> {
	fetch_gdelt_slice_articles_bounded(runtime, query, slice, None).await
}

/// Fetches GDELT DOC 2.0 articles across `[from, to]` by UTC day slice while
/// respecting optional caps on total upstream HTTP pages (`max_pages`) and
/// collected items (`max_items`).
///
/// # Errors
///
/// Returns an error if the query is invalid, `to < from`, the slice count
/// exceeds `max_pages`, or GDELT fails.
pub async fn fetch_gdelt_window_articles_bounded(
	runtime: &ContextRuntime,
	query: &str,
	from: DateTime<Utc>,
	to: DateTime<Utc>,
	max_pages: Option<usize>,
	max_items: Option<usize>,
) -> Result<(Vec<UpsertNewsItemParams>, usize), String> {
	if to < from {
		return Err("`to` must not precede `from`".to_owned());
	}
	let _ = validate_news_query(query)?;

	let slices = plan_gdelt_day_slices(from, to);
	if let Some(cap) = max_pages
		&& slices.len() > cap
	{
		return Err(format!(
			"news fetch requires {} UTC day slices, exceeding the pull-through limit of {cap} pages",
			slices.len()
		));
	}

	let mut seen_urls = BTreeSet::new();
	let mut items = Vec::new();
	let mut total_fetches = 0_usize;

	for (idx, slice) in slices.iter().enumerate() {
		let remaining_slices_after = slices.len().saturating_sub(idx + 1);
		let slice_budget = max_pages.map(|cap| {
			cap.saturating_sub(total_fetches)
				.saturating_sub(remaining_slices_after)
		});
		let (articles, fetched_at, fetches) =
			fetch_gdelt_slice_articles_bounded(runtime, query, *slice, slice_budget).await?;
		total_fetches += fetches;

		for art in articles {
			if max_items.is_some_and(|cap| items.len() >= cap) {
				break;
			}
			if !seen_urls.insert(art.url.clone()) {
				continue;
			}
			items.push(UpsertNewsItemParams {
				url: art.url,
				title: art.title,
				excerpt: None,
				publisher: art.publisher,
				publisher_country: art.publisher_country,
				language: art.language,
				published_at: None,
				first_seen_at: art.first_seen_at,
				mentioned_places: art.mentioned_places,
				fetched_at,
			});
		}
	}

	Ok((items, total_fetches))
}

/// Fetches all GDELT DOC 2.0 articles across `[from, to]` by UTC day slice,
/// without writing to the database.
///
/// # Errors
///
/// Returns an error if the query is invalid, `to < from`, or GDELT fails.
pub async fn fetch_gdelt_window_articles(
	runtime: &ContextRuntime,
	query: &str,
	from: DateTime<Utc>,
	to: DateTime<Utc>,
) -> Result<(Vec<UpsertNewsItemParams>, usize), String> {
	fetch_gdelt_window_articles_bounded(runtime, query, from, to, None, None).await
}

/// Collects news items for `(query, from, to)` from GDELT DOC 2.0, skipping
/// upstream fetches when `skip_if_covered` is true and the coverage ledger
/// already marks the full window complete. Publishes all items and the
/// completed coverage record atomically in one database transaction.
///
/// # Errors
///
/// Returns an error on validation, HTTP, parse, or database failure.
pub async fn ingest_news_window(
	db: &Db,
	runtime: &ContextRuntime,
	query: &str,
	from: DateTime<Utc>,
	to: DateTime<Utc>,
	skip_if_covered: bool,
) -> Result<NewsCollectSummary, String> {
	if to < from {
		return Err("`to` must not precede `from`".to_owned());
	}
	let query_key = validate_news_query(query)?;

	if skip_if_covered {
		let cov = evaluate_news_coverage(db, &query_key, from, to, 0).await?;
		if cov.status == CoverageStatus::Collected {
			return Ok(NewsCollectSummary {
				query_key,
				items_written: 0,
				slices_executed: 0,
				already_covered: true,
			});
		}
	}

	let (items, slices_executed) = fetch_gdelt_window_articles(runtime, query, from, to).await?;
	let tx = db.begin().await.map_err(|e| e.to_string())?;
	let total_written =
		persist_news_batch_in_tx(&tx, &query_key, from, to, items, slices_executed).await?;
	tx.commit().await.map_err(|e| e.to_string())?;

	Ok(NewsCollectSummary {
		query_key,
		items_written: total_written,
		slices_executed,
		already_covered: false,
	})
}

/// Persists a pre-fetched pull-through news batch inside an existing
/// transaction while enforcing the per-call item limit and global news cache
/// budget so anonymous callers cannot grow the database without bound.
///
/// # Errors
///
/// Returns an error if validation fails, the cache budget is exceeded, or the
/// database write fails.
pub async fn persist_pull_through_news_batch_in_tx(
	conn: &impl Connection,
	query: &str,
	from: DateTime<Utc>,
	to: DateTime<Utc>,
	items: Vec<UpsertNewsItemParams>,
	slices_executed: usize,
) -> Result<u64, String> {
	if to < from {
		return Err("`to` must not precede `from`".to_owned());
	}
	let query_key = validate_news_query(query)?;
	if items.len() > NEWS_PULL_THROUGH_MAX_ITEMS_PER_CALL {
		return Err(format!(
			"news batch exceeds pull-through limit of {NEWS_PULL_THROUGH_MAX_ITEMS_PER_CALL} items"
		));
	}
	let stored_items = AtlasNewsItem::query()
		.count(conn)
		.await
		.map_err(|e| format!("failed to count stored news items: {e}"))?;
	if stored_items.saturating_add(items.len() as u64) > NEWS_CACHE_MAX_ITEMS {
		return Err(format!(
			"atlas news cache is full (limit {NEWS_CACHE_MAX_ITEMS} items)"
		));
	}

	persist_news_batch_in_tx(conn, &query_key, from, to, items, slices_executed).await
}

/// Persists a pre-fetched news batch and records coverage inside an existing
/// transaction.
///
/// # Errors
///
/// Returns an error if validation fails or the database write fails.
pub async fn persist_news_batch_in_tx(
	conn: &impl Connection,
	query: &str,
	from: DateTime<Utc>,
	to: DateTime<Utc>,
	items: Vec<UpsertNewsItemParams>,
	slices_executed: usize,
) -> Result<u64, String> {
	let query_key = validate_news_query(query)?;
	let source = ensure_builtin_source(conn, SOURCE_GDELT_DOC).await?;
	let mut earliest: Option<DateTime<Utc>> = None;
	let mut written = 0_u64;

	for item in items {
		let ts = item.published_at.unwrap_or(item.first_seen_at);
		earliest = Some(earliest.map_or(ts, |p| p.min(ts)));
		upsert_news_item(conn, source.id, &source.slug, &query_key, item)
			.await
			.map_err(|e| format!("failed to upsert news item: {e}"))?;
		written += 1;
	}

	record_coverage(
		conn,
		&source,
		&news_coverage_layer(&query_key),
		world_bbox(),
		Some(from),
		Some(to),
		earliest,
		"complete",
		written as i64,
		Some(format!(
			"GDELT DOC 2.0 fetch for `{query_key}` across {slices_executed} page(s); {written} item(s) stored (metadata and links only, never full text)."
		)),
	)
	.await?;

	Ok(written)
}
