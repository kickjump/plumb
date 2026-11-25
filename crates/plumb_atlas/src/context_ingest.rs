//! Deliberate collection, storage and coverage for world events and indexed news.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::HashMap;
use std::str::FromStr;

use chrono::DateTime;
use chrono::Duration;
use chrono::NaiveDate;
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
use crate::eonet::EONET_PAGE_LIMIT;
use crate::eonet::SOURCE_NASA_EONET;
use crate::eonet::build_eonet_query_url;
use crate::eonet::eonet_source_record;
use crate::eonet::parse_eonet_json;
use crate::events::CoverageStatus;
use crate::events::EventAttribution;
use crate::events::EventCollectSummary;
use crate::events::EventKind;
use crate::events::EventPointBasis;
use crate::events::EventRecord;
use crate::events::EventTimeBasis;
use crate::events::MAX_NEWS_EXCERPT_CHARS;
use crate::events::NEWS_MAX_RESPONSE_BYTES;
use crate::events::NEWS_QUERY_MAX_CHARS;
use crate::events::NEWS_SUMMARY_MAX_ROWS;
use crate::events::NewsCollectSummary;
use crate::events::NewsItemRecord;
use crate::events::NewsSummary;
use crate::events::TimePrecision;
pub use crate::events::UpsertNewsItemParams;
use crate::events::WindowCoverage;
use crate::events::evaluate_window_coverage;
use crate::events::normalize_news_title_for_publisher;
use crate::events::normalize_publisher;
use crate::events::normalize_query_key;
use crate::events::summarize_news_items;
use crate::events::truncate_chars;
use crate::events::validate_context_window;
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
use crate::http_client::CachedHttpResponse;
use crate::http_client::PoliteHttpClient;
use crate::ingest::ensure_builtin_source;
use crate::ingest::load_sources_by_slugs;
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
use crate::usgs::ParsedUsgsEvent;
use crate::usgs::SOURCE_USGS_EARTHQUAKES;
use crate::usgs::USGS_MAX_PAGE_LIMIT;
use crate::usgs::UsgsRadiusFilter;
use crate::usgs::build_usgs_query_url;
use crate::usgs::parse_usgs_geojson;
use crate::usgs::usgs_source_record;
use crate::wikipedia::DEFAULT_WIKIPEDIA_API_URL;
use crate::wikipedia::ParsedWikipediaEvent;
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
use crate::wikipedia::portal_page_url;
use crate::wikipedia::recognized_portal_day;
use crate::wikipedia::wikipedia_source_record;

/// Coverage layer prefix for all event collections.
pub const LAYER_EVENTS_PREFIX: &str = "events/v2/";

// Earlier layers did not prove that the responses reached the recorded end.
/// Coverage layer for unfiltered USGS earthquake collections.
pub const LAYER_EVENTS_USGS: &str = "events/v2/usgs-earthquakes/fetch-bounded";

/// Coverage layer for NASA EONET natural event collections.
pub const LAYER_EVENTS_EONET: &str = "events/v2/nasa-eonet/fetch-bounded";

/// Coverage layer for Wikipedia Current Events collections.
pub const LAYER_EVENTS_WIKIPEDIA: &str = "events/v2/wikipedia-current-events";

/// Coverage layer prefix for GDELT news query collections.
pub const LAYER_NEWS_GDELT_PREFIX: &str = "news/gdelt/v2:";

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
	truncate_chars(&format!("v2|{source_slug}|{source_event_id}"), 255)
}

/// Returns the deterministic `item_key` for idempotent upserts into `atlas_news_items`.
pub fn news_item_key(source_slug: &str, query_key: &str, url: &str) -> String {
	let mut hash = Sha256::new();
	hash.update(query_key.as_bytes());
	hash.update(b"\0");
	hash.update(url.as_bytes());
	format!("{source_slug}|v2|{}", hex::encode(hash.finalize()))
}

/// Returns the coverage ledger layer string for a GDELT news query.
pub fn news_coverage_layer(query: &str) -> String {
	let norm = normalize_query_key(query);
	truncate_chars(&format!("{LAYER_NEWS_GDELT_PREFIX}{norm}"), 160)
}

/// Event observations collected with the current provenance and coverage rules.
pub fn stored_events() -> leptoskit_db::Query<AtlasEvent> {
	AtlasEvent::query()
		.filter(|row| row.event_key.gte("v2|".to_owned()) & row.event_key.lt("v2}".to_owned()))
}

/// GDELT links collected with the current coverage rules, indexed by first seen.
pub fn stored_gdelt_links(
	query: &str,
	from: DateTime<Utc>,
	to: DateTime<Utc>,
) -> leptoskit_db::Query<AtlasNewsItem> {
	AtlasNewsItem::query().filter(|row| {
		row.query_key.eq(query.to_owned())
			& row.first_seen_at.gte(from)
			& row.first_seen_at.lte(to)
			& row.item_key.gte("gdelt-doc-2|v2|".to_owned())
			& row.item_key.lt("gdelt-doc-2|v2}".to_owned())
	})
}

/// Returns the coverage ledger layer string for a USGS earthquake collection.
pub fn usgs_coverage_layer(min_magnitude: Option<f64>, area: Option<UsgsRadiusFilter>) -> String {
	match (min_magnitude, area) {
		(Some(mag), Some(area)) => {
			format!(
				"{LAYER_EVENTS_USGS}:min_mag={mag}:area={}",
				radius_key(area)
			)
		}
		(Some(mag), None) => format!("{LAYER_EVENTS_USGS}:min_mag={mag}"),
		(None, Some(area)) => format!("{LAYER_EVENTS_USGS}:area={}", radius_key(area)),
		(None, None) => LAYER_EVENTS_USGS.to_owned(),
	}
}

fn radius_key(area: UsgsRadiusFilter) -> String {
	format!("{:.6},{:.6},{:.3}", area.lat, area.lon, area.radius_km)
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
	let (time_basis, point_basis, attribution) = match row.source_slug.as_str() {
		SOURCE_USGS_EARTHQUAKES => (EventTimeBasis::OriginTime, EventPointBasis::Epicentre, None),
		SOURCE_NASA_EONET => (EventTimeBasis::Observation, EventPointBasis::HazardPoint, None),
		SOURCE_WIKIPEDIA_CURRENT_EVENTS => (
			EventTimeBasis::PortalListing,
			EventPointBasis::LinkedArticle,
			Some(EventAttribution {
				source_page: portal_page_url(row.occurred_at.date_naive()),
				credit: "Wikipedia contributors via Portal:Current events".to_owned(),
				licence_url: "https://creativecommons.org/licenses/by-sa/4.0/".to_owned(),
				changes: "Atlas removed wiki markup, shortened text and may add the topic to the headline. The adapted text is available under CC BY-SA 4.0.".to_owned(),
			}),
		),
		_ => return Err(format!("unknown event source {}", row.source_slug)),
	};

	Ok(EventRecord {
		source_slug: row.source_slug,
		source_event_id: row.source_event_id,
		kind,
		title: row.title,
		summary: row.summary,
		indexed_at: row.occurred_at,
		time_basis,
		time_precision,
		point_basis: lat.map(|_| point_basis),
		lat,
		lon,
		place_label: row.place_label,
		country: row.country,
		url: row.url,
		attribution,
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
	area: Option<UsgsRadiusFilter>,
	source_filter: Option<&str>,
	min_magnitude: Option<f64>,
) -> Result<WindowCoverage, String> {
	let rows = AtlasCoverage::query()
		.filter(|row| {
			row.layer.gte(LAYER_EVENTS_PREFIX.to_owned())
				& row.layer.lt("events/v20".to_owned())
				& row.time_start.lte(to)
				& row.time_end.gte(from)
		})
		.order_by(|row| row.collected_at.desc())
		.all(db)
		.await
		.map_err(|e| format!("failed to query event coverage: {e}"))?;

	let mut entries = Vec::new();
	let mut states = BTreeMap::new();
	let mut by_source = BTreeMap::<String, Vec<CoverageEntry>>::new();
	for row in rows {
		if scope_covers(&row.layer, area, min_magnitude) {
			by_source
				.entry(row.source_slug.clone())
				.or_default()
				.push(coverage_row_to_entry(row));
		}
	}
	let requested = source_filter.map_or_else(|| ALL_EVENT_SOURCES.to_vec(), |slug| vec![slug]);
	for slug in requested {
		let matching = by_source.remove(slug).unwrap_or_default();
		let state = evaluate_window_coverage(from, to, matching);
		states.insert(slug.to_owned(), state.status);
		entries.extend(state.entries);
	}
	let (status, note) = if states
		.values()
		.all(|state| *state == CoverageStatus::Collected)
	{
		(
			CoverageStatus::Collected,
			"All requested catalogues were collected for this scope.",
		)
	} else if states
		.values()
		.all(|state| *state == CoverageStatus::NotCollected)
	{
		(
			CoverageStatus::NotCollected,
			"Nothing has been collected for this scope.",
		)
	} else {
		(
			CoverageStatus::Partial,
			"Some requested catalogue coverage is missing. See each source's state.",
		)
	};
	Ok(WindowCoverage {
		status,
		note: note.to_owned(),
		entries,
		by_source: states,
	})
}

fn scope_covers(layer: &str, area: Option<UsgsRadiusFilter>, min_magnitude: Option<f64>) -> bool {
	let Some(scope) = layer.strip_prefix(LAYER_EVENTS_USGS) else {
		return matches!(layer, LAYER_EVENTS_EONET | LAYER_EVENTS_WIKIPEDIA);
	};
	for constraint in scope.split(':').filter(|part| !part.is_empty()) {
		if let Some(mag) = constraint.strip_prefix("min_mag=") {
			if !mag
				.parse::<f64>()
				.ok()
				.zip(min_magnitude)
				.is_some_and(|(collected, requested)| collected <= requested)
			{
				return false;
			}
		} else if let Some(key) = constraint.strip_prefix("area=") {
			if !area
				.is_some_and(|requested| exact_usgs_area(requested) && radius_key(requested) == key)
			{
				return false;
			}
		} else {
			return false;
		}
	}
	true
}

fn exact_usgs_area(area: UsgsRadiusFilter) -> bool {
	fn exact(value: f64, decimals: usize) -> bool {
		format!("{value:.decimals$}").parse::<f64>() == Ok(value)
	}
	(-90.0..=90.0).contains(&area.lat)
		&& (-180.0..=180.0).contains(&area.lon)
		&& (0.1..=20_001.6).contains(&area.radius_km)
		&& exact(area.lat, 6)
		&& exact(area.lon, 6)
		&& exact(area.radius_km, 3)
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
) -> Result<WindowCoverage, String> {
	let layer = news_coverage_layer(query);
	let rows = AtlasCoverage::query()
		.filter(|row| row.layer.eq(layer.clone()) & row.time_start.lte(to) & row.time_end.gte(from))
		.order_by(|row| row.collected_at.desc())
		.all(db)
		.await
		.map_err(|e| format!("failed to query news coverage: {e}"))?;

	let entries: Vec<CoverageEntry> = rows.into_iter().map(coverage_row_to_entry).collect();
	let mut coverage = evaluate_window_coverage(from, to, entries);
	coverage
		.by_source
		.insert(SOURCE_GDELT_DOC.to_owned(), coverage.status);
	Ok(coverage)
}

/// Returns a read revision for event and news queries. Each publication
/// appends a ledger record in the same transaction as its data changes.
///
/// # Errors
///
/// Returns an error if the ledger cannot be read.
pub async fn context_revision(db: &impl Read) -> leptoskit_db::Result<u64> {
	AtlasCoverage::query()
		.filter(|row| {
			(row.layer.gte(LAYER_EVENTS_PREFIX.to_owned()) & row.layer.lt("events/v20".to_owned()))
				| (row.layer.gte(LAYER_NEWS_GDELT_PREFIX.to_owned())
					& row.layer.lt("news/gdelt/v2;".to_owned()))
		})
		.count(db)
		.await
}

/// Requires all reads in a response to use the same publication revision.
///
/// # Errors
///
/// Returns a retry message if collection committed between reads.
pub async fn verify_context_revision(db: &impl Read, revision: u64) -> Result<(), String> {
	if context_revision(db)
		.await
		.map_err(|error| error.to_string())?
		!= revision
	{
		return Err("Atlas collection changed while reading. Retry the query.".to_owned());
	}
	Ok(())
}

/// Returns indexed link counts and bounded headline and domain breakdowns.
///
/// # Errors
///
/// Returns an error if the database cannot be queried.
pub async fn read_news_summary(
	db: &impl Read,
	query_key: &str,
	from: DateTime<Utc>,
	to: DateTime<Utc>,
) -> Result<NewsSummary, String> {
	let revision = context_revision(db)
		.await
		.map_err(|error| error.to_string())?;
	let coverage = evaluate_news_coverage(db, query_key, from, to).await?;
	let total = stored_gdelt_links(query_key, from, to)
		.count(db)
		.await
		.map_err(|error| error.to_string())?;
	let rows = stored_gdelt_links(query_key, from, to)
		.order_by(|row| row.first_seen_at.asc())
		.order_by(|row| row.item_key.asc())
		.limit(NEWS_SUMMARY_MAX_ROWS)
		.all(db)
		.await
		.map_err(|error| error.to_string())?;
	let items: Vec<_> = rows.into_iter().map(news_row_to_record).collect();
	let sources = load_sources_by_slugs(db, &[SOURCE_GDELT_DOC.to_owned()]).await?;
	verify_context_revision(db, revision).await?;

	Ok(summarize_news_items(
		query_key,
		from,
		to,
		&items,
		total,
		sources.into_values().collect(),
		coverage,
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

fn observed_through(to: DateTime<Utc>, fetched_at: DateTime<Utc>) -> DateTime<Utc> {
	DateTime::from_timestamp_millis(to.min(fetched_at).timestamp_millis())
		.expect("UTC date has a millisecond representation")
}

/// Collects earthquakes from USGS FDSNWS for the elapsed part of `[from, to]` (with optional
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
	validate_context_window(from, to)?;
	if !area.is_none_or(exact_usgs_area)
		|| min_magnitude.is_some_and(|magnitude| !magnitude.is_finite())
	{
		return Err("USGS requires a finite minimum magnitude and, for a radius search, coordinates to six decimals and a radius of 0.1–20,001.6 km to three decimals".to_owned());
	}
	let request_end = observed_through(to, Utc::now());
	if request_end < from {
		return Ok(0);
	}
	let (pages, covered_through) =
		fetch_usgs_pages(runtime, from, request_end, min_magnitude, area).await?;

	if covered_through < from {
		return Ok(0);
	}

	let source = ensure_builtin_source(db, SOURCE_USGS_EARTHQUAKES).await?;
	let tx = db.begin().await.map_err(|e| e.to_string())?;
	let mut total_written = 0_u64;
	let mut earliest: Option<DateTime<Utc>> = None;

	for UsgsPage { events, fetched_at } in pages {
		for ev in events
			.into_iter()
			.filter(|event| (from..=covered_through).contains(&event.occurred_at))
		{
			earliest = Some(earliest.map_or(ev.occurred_at, |p| p.min(ev.occurred_at)));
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
	let layer = usgs_coverage_layer(min_magnitude, area);
	let note = usgs_coverage_note(min_magnitude, area, total_written);

	record_coverage(
		&tx,
		&source,
		&layer,
		bbox,
		Some(from),
		Some(covered_through),
		earliest,
		"complete",
		total_written as i64,
		Some(note),
	)
	.await?;

	tx.commit().await.map_err(|e| e.to_string())?;
	Ok(total_written)
}

struct UsgsPage {
	events: Vec<ParsedUsgsEvent>,
	fetched_at: DateTime<Utc>,
}

async fn fetch_usgs_pages(
	runtime: &ContextRuntime,
	from: DateTime<Utc>,
	request_end: DateTime<Utc>,
	min_magnitude: Option<f64>,
	area: Option<UsgsRadiusFilter>,
) -> Result<(Vec<UsgsPage>, DateTime<Utc>), String> {
	let mut offset = 1_u32;
	let mut pages = Vec::new();
	let mut covered_through = request_end;
	let mut seen = BTreeSet::new();

	loop {
		let url = build_usgs_query_url(
			&runtime.usgs_url,
			from,
			request_end,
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
		let events = match resp.status {
			200 => parse_usgs_geojson(&resp.body)?,
			204 => Vec::new(),
			status => return Err(format!("Unexpected USGS HTTP status {status}")),
		};
		let page_len = events.len();
		covered_through = observed_through(covered_through, resp.fetched_at);

		for event in &events {
			if !seen.insert(event.source_event_id.clone()) {
				return Err(
					"USGS result changed or repeated during pagination; collect a shorter window"
						.to_owned(),
				);
			}
		}
		pages.push(UsgsPage {
			events,
			fetched_at: resp.fetched_at,
		});

		if page_len < USGS_MAX_PAGE_LIMIT as usize {
			return Ok((pages, covered_through));
		}
		offset = offset
			.checked_add(USGS_MAX_PAGE_LIMIT)
			.ok_or_else(|| "USGS offset overflow; collect a shorter window".to_owned())?;
	}
}

fn usgs_coverage_note(
	min_magnitude: Option<f64>,
	area: Option<UsgsRadiusFilter>,
	total_written: u64,
) -> String {
	match (min_magnitude, area) {
		(Some(m), Some(a)) => {
			format!(
				"USGS earthquakes (M >= {m}) within {:.0} km of ({:.2}, {:.2}); {total_written} stored.",
				a.radius_km, a.lat, a.lon
			)
		}
		(Some(m), None) => {
			format!("USGS earthquakes worldwide (M >= {m}); {total_written} stored.")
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

/// Collects natural events from NASA EONET v3 for the elapsed part of `[from, to]`, then publishes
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
	validate_context_window(from, to)?;
	let request_end = observed_through(to, Utc::now());
	if request_end < from {
		return Ok(0);
	}
	let url = build_eonet_query_url(&runtime.eonet_url, from, request_end, EONET_PAGE_LIMIT)?;
	let resp = runtime
		.http
		.get_cached(&url)
		.await
		.map_err(|e| format!("NASA EONET request failed: {e}"))?;
	if resp.status != 200 {
		return Err(format!("Unexpected EONET HTTP status {}", resp.status));
	}
	let fetched_at = resp.fetched_at;
	let covered_through = observed_through(request_end, fetched_at);
	if covered_through < from {
		return Ok(0);
	}
	let parsed = parse_eonet_json(&resp.body, from, covered_through)?;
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
		Some(covered_through),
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
	validate_context_window(from, to)?;
	let source = ensure_builtin_source(db, SOURCE_WIKIPEDIA_CURRENT_EVENTS).await?;
	let days = dates_in_window(from, to);
	let PortalCollection {
		all_events,
		fetched_days,
		gaps,
	} = fetch_portal_listings(runtime, &days).await?;

	let located_count = all_events.iter().filter(|e| e.location.is_some()).count();
	let earliest = all_events.iter().map(|e| e.occurred_at).min();
	let tx = db.begin().await.map_err(|e| e.to_string())?;
	let mut written = 0_u64;

	for date in fetched_days.keys() {
		let midnight = date.and_time(chrono::NaiveTime::MIN).and_utc();
		AtlasEvent::query()
			.filter(|row| {
				row.source_slug
					.eq(SOURCE_WIKIPEDIA_CURRENT_EVENTS.to_owned())
					& row.occurred_at.eq(midnight)
			})
			.delete(&tx)
			.await
			.map_err(|error| format!("failed to replace Wikipedia listings for {date}: {error}"))?;
	}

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
				fetched_at: fetched_days[&ev.occurred_at.date_naive()],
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
		if gaps.is_empty() { "complete" } else { "partial" },
		written as i64,
		Some(format!(
			"Wikipedia Portal:Current events (CC BY-SA 4.0) across {} day(s); {written} listings stored ({located_count} with linked-article coordinates). {}",
			days.len(),
			truncate_chars(&gaps.join("; "), 1500),
		)),
	)
	.await?;

	tx.commit().await.map_err(|e| e.to_string())?;
	Ok(written)
}

struct PortalCollection {
	all_events: Vec<ParsedWikipediaEvent>,
	fetched_days: BTreeMap<NaiveDate, DateTime<Utc>>,
	gaps: Vec<String>,
}

async fn fetch_portal_listings(
	runtime: &ContextRuntime,
	days: &[NaiveDate],
) -> Result<PortalCollection, String> {
	let mut all_events = Vec::new();
	let mut fetched_days = BTreeMap::new();
	let mut gaps = Vec::new();

	for day_chunk in days.chunks(crate::wikipedia::WIKIPEDIA_BATCH_SIZE) {
		let titles: Vec<String> = day_chunk.iter().map(|&d| portal_page_title(d)).collect();
		let url = build_wikitext_batch_url(&runtime.wikipedia_api_url, &titles)?;
		let resp = runtime
			.http
			.get_cached(&url)
			.await
			.map_err(|e| format!("Wikipedia portal request failed: {e}"))?;
		if resp.status != 200 {
			return Err(format!(
				"Unexpected Wikipedia portal HTTP status {}",
				resp.status
			));
		}
		let pages = parse_wikitext_batch_response(&resp.body, day_chunk)?;

		for &date in day_chunk {
			let Some((_, wikitext)) = pages.iter().find(|(page_date, _)| *page_date == date) else {
				gaps.push(format!("{date}: daily revision missing or redirected"));
				continue;
			};
			let events = parse_portal_day_wikitext(date, wikitext);
			if !recognized_portal_day(wikitext, &events) {
				gaps.push(format!("{date}: unrecognized daily listing"));
				continue;
			}
			if date >= resp.fetched_at.date_naive() {
				gaps.push(format!("{date}: fetched before the listing day closed"));
			}
			fetched_days.insert(date, resp.fetched_at);
			all_events.extend(events);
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
		if resp.status != 200 {
			return Err(format!(
				"Unexpected Wikipedia GeoData HTTP status {}",
				resp.status
			));
		}
		let parsed_coords = parse_coordinates_batch_response(&resp.body)?;
		coords.extend(parsed_coords);
	}

	attach_coordinates(&mut all_events, &coords);

	Ok(PortalCollection {
		all_events,
		fetched_days,
		gaps,
	})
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
/// Returns an error for an invalid window or source selection. Source failures
/// appear in the result and do not prevent other sources from being collected.
pub async fn ingest_events_window(
	db: &Db,
	runtime: &ContextRuntime,
	from: DateTime<Utc>,
	to: DateTime<Utc>,
	area: Option<UsgsRadiusFilter>,
	min_magnitude: Option<f64>,
	sources: Option<&[String]>,
) -> Result<EventCollectSummary, String> {
	validate_context_window(from, to)?;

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
	let mut source_errors = BTreeMap::new();
	let mut total = 0_u64;

	for slug in &slugs {
		let result = match *slug {
			SOURCE_USGS_EARTHQUAKES => {
				ingest_usgs_events(db, runtime, from, to, min_magnitude, area).await
			}
			SOURCE_NASA_EONET => ingest_eonet_events(db, runtime, from, to).await,
			SOURCE_WIKIPEDIA_CURRENT_EVENTS => ingest_wikipedia_events(db, runtime, from, to).await,
			other => Err(format!("unknown event source {other}")),
		};
		match result {
			Ok(written) => {
				by_source.insert((*slug).to_owned(), written);
				total += written;
			}
			Err(error) => {
				source_errors.insert((*slug).to_owned(), error);
			}
		}
	}

	Ok(EventCollectSummary {
		events_written: total,
		by_source,
		steps_executed: slugs.len(),
		source_errors,
	})
}

/// Collects a complete, in-retention GDELT window and publishes it atomically.
///
/// With `reuse`, previously collected coverage and successful raw responses
/// can satisfy the request. A forced collection fetches fresh responses.
///
/// # Errors
///
/// Returns an error without publishing the window if any slice fails, is
/// out of retention when indexed, or remains saturated after subdivision.
pub async fn ingest_news_window(
	db: &Db,
	runtime: &ContextRuntime,
	query: &str,
	from: DateTime<Utc>,
	to: DateTime<Utc>,
	reuse: bool,
) -> Result<NewsCollectSummary, String> {
	validate_context_window(from, to)?;
	if to >= Utc::now() {
		return Err("GDELT collection requires an elapsed, ordered time window".to_owned());
	}
	let query_key = validate_news_query(query)?;
	if reuse
		&& evaluate_news_coverage(db, &query_key, from, to)
			.await?
			.status
			== CoverageStatus::Collected
	{
		return Ok(NewsCollectSummary {
			query_key,
			items_written: 0,
			slices_executed: 0,
			already_covered: true,
		});
	}

	let IndexedWindow {
		articles,
		slices_executed,
	} = fetch_indexed_window(runtime, query, from, to, reuse).await?;

	let tx = db.begin().await.map_err(|error| error.to_string())?;
	let source = ensure_builtin_source(&tx, SOURCE_GDELT_DOC).await?;
	AtlasNewsItem::query()
		.filter(|row| {
			row.query_key.eq(query_key.clone())
				& row.first_seen_at.gte(from)
				& row.first_seen_at.lte(to)
		})
		.delete(&tx)
		.await
		.map_err(|error| format!("failed to replace prior GDELT items: {error}"))?;

	let earliest = articles
		.values()
		.map(|(article, _)| article.first_seen_at)
		.min();
	let written = articles.len() as u64;
	for (article, fetched_at) in articles.into_values() {
		upsert_news_item(
			&tx,
			source.id,
			&source.slug,
			&query_key,
			UpsertNewsItemParams {
				url: article.url,
				title: article.title,
				excerpt: None,
				publisher: article.publisher,
				publisher_country: article.publisher_country,
				language: article.language,
				published_at: None,
				first_seen_at: article.first_seen_at,
				mentioned_places: article.mentioned_places,
				fetched_at,
			},
		)
		.await
		.map_err(|error| format!("failed to store GDELT article: {error}"))?;
	}

	record_coverage(
		&tx,
		&source,
		&news_coverage_layer(&query_key),
		world_bbox(),
		Some(from),
		Some(to),
		earliest,
		"complete",
		written as i64,
		Some(format!(
			"GDELT DOC indexed results across {slices_executed} responses; {written} unique URLs."
		)),
	)
	.await?;
	tx.commit().await.map_err(|error| error.to_string())?;

	Ok(NewsCollectSummary {
		query_key,
		items_written: written,
		slices_executed,
		already_covered: false,
	})
}

struct IndexedWindow {
	articles: BTreeMap<String, (ParsedGdeltArticle, DateTime<Utc>)>,
	slices_executed: usize,
}

async fn fetch_indexed_window(
	runtime: &ContextRuntime,
	query: &str,
	from: DateTime<Utc>,
	to: DateTime<Utc>,
	reuse: bool,
) -> Result<IndexedWindow, String> {
	let mut pending = plan_gdelt_day_slices(from, to);
	if pending.is_empty() {
		return Err("GDELT collection requires at least one whole UTC second".to_owned());
	}
	pending.reverse();
	let mut slices_executed = 0;
	let mut articles = BTreeMap::new();

	while let Some(slice) = pending.pop() {
		let url = build_gdelt_artlist_url(
			&runtime.gdelt_url,
			query.trim(),
			slice.start,
			slice.end,
			GDELT_MAX_RECORDS,
		)?;
		let response = fetch_index_response(runtime, &url, slice, reuse).await?;
		if response.status != 200 {
			return Err(format!(
				"Unexpected GDELT HTTP status {} for {}",
				response.status, slice.start
			));
		}

		if slice.start < response.fetched_at - Duration::days(90) {
			return Err(format!(
				"GDELT slice {} is outside the rolling index window at fetch time",
				slice.start
			));
		}
		if slice.end >= response.fetched_at {
			return Err(format!(
				"GDELT slice ending {} was fetched before it closed; refresh it with --force",
				slice.end
			));
		}

		slices_executed += 1;
		let parsed = parse_gdelt_artlist_json(&response.body)?;
		if parsed.len() >= GDELT_MAX_RECORDS as usize {
			let Some((left, right)) = split_slice_in_half(slice) else {
				return Err(format!(
					"GDELT slice {} through {} still reached the record limit; collection was not published",
					slice.start, slice.end
				));
			};
			pending.push(right);
			pending.push(left);
			continue;
		}

		for article in parsed {
			if article.first_seen_at < slice.start || article.first_seen_at > slice.end {
				return Err(format!(
					"GDELT returned an article outside the requested slice starting {}",
					slice.start
				));
			}
			articles
				.entry(article.url.clone())
				.or_insert((article, response.fetched_at));
		}
	}

	Ok(IndexedWindow {
		articles,
		slices_executed,
	})
}

async fn fetch_index_response(
	runtime: &ContextRuntime,
	url: &str,
	slice: GdeltSlice,
	reuse: bool,
) -> Result<CachedHttpResponse, String> {
	let expired = slice.start < Utc::now() - Duration::days(90);
	if expired && !reuse {
		return Err(format!(
			"GDELT slice {} is outside the rolling index window; a live refresh would be incomplete",
			slice.start
		));
	}

	let response = if expired {
		runtime
			.http
			.clone()
			.offline()
			.get_cached_bounded(url, NEWS_MAX_RESPONSE_BYTES)
			.await
	} else if reuse {
		runtime
			.http
			.get_cached_bounded(url, NEWS_MAX_RESPONSE_BYTES)
			.await
	} else {
		runtime
			.http
			.get_fresh_bounded(url, NEWS_MAX_RESPONSE_BYTES)
			.await
	};
	response.map_err(|error| {
		let eligibility = if expired {
			" outside the rolling index window"
		} else {
			""
		};
		format!(
			"GDELT slice {} through {}{eligibility} failed: {error}",
			slice.start, slice.end
		)
	})
}
