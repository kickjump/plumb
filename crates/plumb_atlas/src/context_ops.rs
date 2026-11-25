//! Typed `leptoskit_rpc` operations and resumable background jobs for world
//! events (`atlas_events`) and news coverage (`atlas_news_items`).
//!
//! Every news operation explicitly documents and returns the epistemic notice:
//! **a news item's existence is evidence that something was published, not that
//! it happened.**

#![expect(
	missing_docs,
	reason = "leptoskit_rpc operation macros generate argument structs without per-field docstrings"
)]
#![cfg_attr(
	feature = "service",
	expect(
		clippy::missing_errors_doc,
		reason = "every RPC operation returns rpc::Error on invalid input or database/network failure"
	)
)]

#[cfg(feature = "service")]
use std::collections::BTreeMap;
#[cfg(feature = "service")]
use std::collections::BTreeSet;
#[cfg(feature = "service")]
use std::sync::OnceLock;

use chrono::DateTime;
#[cfg(feature = "service")]
use chrono::Duration;
use chrono::Utc;
#[cfg(feature = "service")]
use leptoskit_db::geo::Geography;
#[cfg(feature = "service")]
use leptoskit_db::geo::Meters;
#[cfg(feature = "service")]
use leptoskit_db::geo::Point;
use leptoskit_rpc as rpc;
#[cfg(feature = "service")]
use tokio::sync::Mutex;
#[cfg(feature = "service")]
use tokio::sync::Semaphore;

#[cfg(feature = "service")]
use crate::context_ingest::ALL_EVENT_SOURCES;
#[cfg(feature = "service")]
use crate::context_ingest::ContextRuntime;
#[cfg(feature = "service")]
use crate::context_ingest::LAYER_EVENTS_PREFIX;
#[cfg(feature = "service")]
use crate::context_ingest::check_news_pull_through_guard;
#[cfg(feature = "service")]
use crate::context_ingest::evaluate_events_coverage;
#[cfg(feature = "service")]
use crate::context_ingest::evaluate_news_coverage;
#[cfg(feature = "service")]
use crate::context_ingest::event_row_to_record;
#[cfg(feature = "service")]
use crate::context_ingest::fetch_gdelt_slice_articles;
#[cfg(feature = "service")]
use crate::context_ingest::fetch_gdelt_window_articles_bounded;
#[cfg(feature = "service")]
use crate::context_ingest::ingest_eonet_events;
#[cfg(feature = "service")]
use crate::context_ingest::ingest_news_window;
#[cfg(feature = "service")]
use crate::context_ingest::ingest_usgs_events;
#[cfg(feature = "service")]
use crate::context_ingest::ingest_wikipedia_events;
#[cfg(feature = "service")]
use crate::context_ingest::lookup_context_runtime;
#[cfg(feature = "service")]
use crate::context_ingest::news_coverage_layer;
#[cfg(feature = "service")]
use crate::context_ingest::news_row_to_record;
#[cfg(feature = "service")]
use crate::context_ingest::persist_pull_through_news_batch_in_tx;
#[cfg(feature = "service")]
use crate::context_ingest::resolve_event_source_slug;
#[cfg(feature = "service")]
use crate::context_ingest::validate_news_query;
#[cfg(feature = "service")]
use crate::eonet::SOURCE_NASA_EONET;
#[cfg(feature = "service")]
use crate::events::CoverageStatus;
#[cfg(feature = "service")]
use crate::events::EVENT_QUERY_DEFAULT_LIMIT;
#[cfg(feature = "service")]
use crate::events::EVENT_QUERY_MAX_LIMIT;
#[cfg(feature = "service")]
use crate::events::EVENT_QUERY_MAX_OFFSET;
#[cfg(feature = "service")]
use crate::events::EventDayCount;
use crate::events::EventKind;
use crate::events::EventTimeline;
use crate::events::EventsPage;
#[cfg(feature = "service")]
use crate::events::NEWS_EPISTEMIC_NOTE;
#[cfg(feature = "service")]
use crate::events::NEWS_PULL_THROUGH_MAX_CONCURRENT;
#[cfg(feature = "service")]
use crate::events::NEWS_PULL_THROUGH_MAX_ITEMS_PER_CALL;
#[cfg(feature = "service")]
use crate::events::NEWS_PULL_THROUGH_MAX_UPSTREAM_PAGES;
#[cfg(feature = "service")]
use crate::events::NEWS_PULL_THROUGH_MAX_WINDOW_DAYS;
#[cfg(feature = "service")]
use crate::events::NEWS_QUERY_DEFAULT_LIMIT;
#[cfg(feature = "service")]
use crate::events::NEWS_QUERY_MAX_LIMIT;
#[cfg(feature = "service")]
use crate::events::NEWS_QUERY_MAX_OFFSET;
#[cfg(feature = "service")]
use crate::events::NearbyEvent;
#[cfg(feature = "service")]
use crate::events::NewsItemRecord;
use crate::events::NewsPage;
use crate::events::NewsSummary as NewsSummaryReport;
use crate::events::UpsertNewsItemParams;
#[cfg(feature = "service")]
use crate::events::summarize_news_items;
#[cfg(feature = "service")]
use crate::gdelt::SOURCE_GDELT_DOC;
#[cfg(feature = "service")]
use crate::gdelt::plan_gdelt_day_slices;
#[cfg(feature = "service")]
use crate::ingest::AtlasRuntime;
#[cfg(feature = "service")]
use crate::ingest::load_sources_by_slugs;
#[cfg(feature = "service")]
use crate::schema::AtlasEvent;
#[cfg(feature = "service")]
use crate::schema::AtlasNewsItem;
use crate::types::EnqueuedIngest;
#[cfg(feature = "service")]
use crate::usgs::SOURCE_USGS_EARTHQUAKES;
#[cfg(feature = "service")]
use crate::usgs::UsgsRadiusFilter;
#[cfg(feature = "service")]
use crate::wikipedia::SOURCE_WIKIPEDIA_CURRENT_EVENTS;

/// Maximum allowed radius in kilometres for spatial event queries (covers the entire globe).
pub const MAX_EVENT_RADIUS_KM: f64 = 20_050.0;

#[cfg(feature = "service")]
const NEWS_GATE_SLOTS: usize = 16;

#[cfg(feature = "service")]
struct NewsPullThroughLimiter {
	active: Semaphore,
	in_flight: [Mutex<()>; NEWS_GATE_SLOTS],
}

#[cfg(feature = "service")]
impl NewsPullThroughLimiter {
	fn gate(&self, query_key: &str) -> &Mutex<()> {
		let mut hash = 0_usize;
		for byte in query_key.as_bytes() {
			hash = hash.wrapping_mul(31).wrapping_add(usize::from(*byte));
		}
		&self.in_flight[hash % NEWS_GATE_SLOTS]
	}
}

#[cfg(feature = "service")]
fn news_pull_through_limiter() -> &'static NewsPullThroughLimiter {
	static LIMITER: OnceLock<NewsPullThroughLimiter> = OnceLock::new();
	LIMITER.get_or_init(|| {
		NewsPullThroughLimiter {
			active: Semaphore::new(NEWS_PULL_THROUGH_MAX_CONCURRENT),
			in_flight: std::array::from_fn(|_| Mutex::new(())),
		}
	})
}

/// Returns dated events within `radius_km` of `(lat, lon)` and inside the
/// inclusive time window `[from, to]`, filterable by kind, source, and minimum
/// magnitude, ordered nearest first and most recent first on ties, bounded and
/// paginated.
///
/// The returned `coverage` field explicitly distinguishes "nothing collected for
/// this window" (`CoverageStatus::NotCollected`) from "collected, and nothing
/// matched" (`CoverageStatus::Collected`).
#[cfg_attr(
	feature = "service",
	expect(
		clippy::too_many_arguments,
		reason = "RPC query arguments map directly to the typed wire schema"
	)
)]
#[rpc::query(service = "atlas")]
pub async fn events_nearby(
	cx: &rpc::QueryCx,
	lat: f64,
	lon: f64,
	radius_km: f64,
	from: DateTime<Utc>,
	to: DateTime<Utc>,
	#[serde(default)] kinds: Option<Vec<EventKind>>,
	#[serde(default)] source: Option<String>,
	#[serde(default)] min_magnitude: Option<f64>,
	#[serde(default)] limit: Option<u32>,
	#[serde(default)] offset: Option<u32>,
) -> rpc::Result<EventsPage> {
	validate_point_and_radius(lat, lon, radius_km)?;
	validate_window(from, to)?;
	let offset = validate_offset(offset, EVENT_QUERY_MAX_OFFSET)?;

	let limit = limit
		.unwrap_or(EVENT_QUERY_DEFAULT_LIMIT)
		.clamp(1, EVENT_QUERY_MAX_LIMIT);
	let here = Geography(Point::new(lon, lat));
	let radius_m = radius_km * 1_000.0;
	let kind_strings: Option<Vec<String>> = kinds
		.filter(|k| !k.is_empty())
		.map(|list| list.into_iter().map(|k| k.as_str().to_owned()).collect());

	let mut rows = AtlasEvent::query()
		.filter(|row| {
			let mut expr = row.location.within_distance(&here, Meters(radius_m))
				& row.occurred_at.gte(from)
				& row.occurred_at.lte(to);

			if let Some(ref ks) = kind_strings {
				expr = expr & row.kind.in_list(ks.clone());
			}
			if let Some(ref src) = source {
				expr = expr & row.source_slug.eq(src.clone());
			}
			if let Some(mag) = min_magnitude {
				expr = expr & row.magnitude.gte(mag);
			}
			expr
		})
		.nearest(|row| row.location, &here)
		.order_by(|row| row.occurred_at.desc())
		.with_distance()
		.limit(u64::from(limit) + 1)
		.offset(u64::from(offset))
		.all(cx.db())
		.await?;

	let has_more = rows.len() > limit as usize;
	rows.truncate(limit as usize);

	let mut slugs = BTreeSet::new();
	let mut items = Vec::with_capacity(rows.len());

	for (row, distance) in rows {
		slugs.insert(row.source_slug.clone());
		let event = event_row_to_record(row).map_err(rpc::Error::server)?;
		items.push(NearbyEvent {
			event,
			distance_km: distance.0 / 1_000.0,
		});
	}

	let slug_list: Vec<String> = slugs.into_iter().collect();
	let source_map = load_sources_by_slugs(cx.db(), &slug_list)
		.await
		.map_err(rpc::Error::server)?;

	let coverage = evaluate_events_coverage(
		cx.db(),
		from,
		to,
		Some((lat, lon)),
		source.as_deref(),
		min_magnitude,
		items.len(),
	)
	.await
	.map_err(rpc::Error::server)?;

	Ok(EventsPage {
		items,
		limit,
		offset,
		has_more,
		next_offset: has_more.then_some(offset.saturating_add(limit)),
		sources: source_map.into_values().collect(),
		coverage,
	})
}

/// Returns event counts per UTC day broken down by kind for the inclusive window
/// `[from, to]`, optionally restricted to a distance from `(lat, lon)`, specific
/// kinds, a single source, or a minimum magnitude.
///
/// The returned `coverage` field explicitly distinguishes "nothing collected for
/// this window" from "collected, and nothing happened".
#[cfg_attr(
	feature = "service",
	expect(
		clippy::too_many_arguments,
		reason = "RPC query arguments map directly to the typed wire schema"
	)
)]
#[rpc::query(service = "atlas")]
pub async fn event_counts_by_day(
	cx: &rpc::QueryCx,
	from: DateTime<Utc>,
	to: DateTime<Utc>,
	#[serde(default)] lat: Option<f64>,
	#[serde(default)] lon: Option<f64>,
	#[serde(default)] radius_km: Option<f64>,
	#[serde(default)] kinds: Option<Vec<EventKind>>,
	#[serde(default)] source: Option<String>,
	#[serde(default)] min_magnitude: Option<f64>,
) -> rpc::Result<EventTimeline> {
	validate_window(from, to)?;

	let spatial = match (lat, lon, radius_km) {
		(Some(la), Some(lo), Some(rk)) => {
			validate_point_and_radius(la, lo, rk)?;
			Some((la, lo, rk))
		}
		(None, None, None) => None,
		_ => {
			return Err(rpc::Error::invalid(
				"spatial filter requires all three of `lat`, `lon`, and `radius_km`",
			));
		}
	};

	let kind_strings: Option<Vec<String>> = kinds
		.filter(|k| !k.is_empty())
		.map(|list| list.into_iter().map(|k| k.as_str().to_owned()).collect());

	let rows = AtlasEvent::query()
		.filter(|row| {
			let mut expr = row.occurred_at.gte(from) & row.occurred_at.lte(to);

			if let Some((la, lo, rk)) = spatial {
				let here = Geography(Point::new(lo, la));
				expr = expr & row.location.within_distance(&here, Meters(rk * 1_000.0));
			}
			if let Some(ref ks) = kind_strings {
				expr = expr & row.kind.in_list(ks.clone());
			}
			if let Some(ref src) = source {
				expr = expr & row.source_slug.eq(src.clone());
			}
			if let Some(mag) = min_magnitude {
				expr = expr & row.magnitude.gte(mag);
			}
			expr
		})
		.order_by(|row| row.occurred_at.asc())
		.all(cx.db())
		.await?;

	let (days, counts_by_kind, counts_by_source, slugs) = aggregate_event_counts(rows);
	let total_events: u64 = counts_by_kind.values().sum();
	let slug_list: Vec<String> = slugs.into_iter().collect();
	let source_map = load_sources_by_slugs(cx.db(), &slug_list)
		.await
		.map_err(rpc::Error::server)?;

	let coverage = evaluate_events_coverage(
		cx.db(),
		from,
		to,
		spatial.map(|(la, lo, _)| (la, lo)),
		source.as_deref(),
		min_magnitude,
		total_events as usize,
	)
	.await
	.map_err(rpc::Error::server)?;

	Ok(EventTimeline {
		from,
		to,
		days,
		total_events,
		counts_by_kind,
		counts_by_source,
		sources: source_map.into_values().collect(),
		coverage,
	})
}

#[cfg(feature = "service")]
#[expect(
	clippy::type_complexity,
	reason = "internal aggregation tuple unpacked directly by event_counts_by_day"
)]
fn aggregate_event_counts(
	rows: Vec<AtlasEvent>,
) -> (
	Vec<EventDayCount>,
	BTreeMap<String, u64>,
	BTreeMap<String, u64>,
	BTreeSet<String>,
) {
	let mut by_day: BTreeMap<String, BTreeMap<String, u64>> = BTreeMap::new();
	let mut counts_by_kind: BTreeMap<String, u64> = BTreeMap::new();
	let mut counts_by_source: BTreeMap<String, u64> = BTreeMap::new();
	let mut slugs = BTreeSet::new();

	for row in rows {
		let day = row.occurred_at.format("%Y-%m-%d").to_string();
		*by_day
			.entry(day)
			.or_default()
			.entry(row.kind.clone())
			.or_default() += 1;
		*counts_by_kind.entry(row.kind).or_default() += 1;
		*counts_by_source.entry(row.source_slug.clone()).or_default() += 1;
		slugs.insert(row.source_slug);
	}

	let days = by_day
		.into_iter()
		.map(|(date, by_kind)| {
			let total = by_kind.values().sum();
			EventDayCount {
				date,
				total,
				by_kind,
			}
		})
		.collect();

	(days, counts_by_kind, counts_by_source, slugs)
}

/// Reads already-stored news items for `query` within `[from, to]` without
/// touching the network.
///
/// **Epistemic caveat:** A news item's existence is evidence that something was
/// published, not that it happened.
#[rpc::query(service = "atlas")]
pub async fn stored_news_for_query(
	cx: &rpc::QueryCx,
	query: String,
	from: DateTime<Utc>,
	to: DateTime<Utc>,
	#[serde(default)] limit: Option<u32>,
	#[serde(default)] offset: Option<u32>,
) -> rpc::Result<NewsPage> {
	validate_window(from, to)?;
	let query_key = validate_news_query(&query).map_err(rpc::Error::invalid)?;
	let offset = validate_offset(offset, NEWS_QUERY_MAX_OFFSET)?;

	let limit = limit
		.unwrap_or(NEWS_QUERY_DEFAULT_LIMIT)
		.clamp(1, NEWS_QUERY_MAX_LIMIT);

	let mut rows = AtlasNewsItem::query()
		.filter(|row| {
			row.query_key.eq(query_key.clone())
				& ((row.published_at.is_not_null()
					& row.published_at.gte(from)
					& row.published_at.lte(to))
					| (row.published_at.is_null()
						& row.first_seen_at.gte(from)
						& row.first_seen_at.lte(to)))
		})
		.order_by(|row| row.first_seen_at.desc())
		.order_by(|row| row.url.asc())
		.limit(u64::from(limit) + 1)
		.offset(u64::from(offset))
		.all(cx.db())
		.await?;

	let has_more = rows.len() > limit as usize;
	rows.truncate(limit as usize);

	let mut slugs = BTreeSet::new();
	let mut items = Vec::with_capacity(rows.len());

	for row in rows {
		slugs.insert(row.source_slug.clone());
		items.push(news_row_to_record(row));
	}

	let slug_list: Vec<String> = slugs.into_iter().collect();
	let source_map = load_sources_by_slugs(cx.db(), &slug_list)
		.await
		.map_err(rpc::Error::server)?;

	let coverage = evaluate_news_coverage(cx.db(), &query_key, from, to, items.len())
		.await
		.map_err(rpc::Error::server)?;

	Ok(NewsPage {
		query: query_key,
		from,
		to,
		items,
		limit,
		offset,
		has_more,
		next_offset: has_more.then_some(offset.saturating_add(limit)),
		fetched_from_upstream: false,
		sources: source_map.into_values().collect(),
		coverage,
		epistemic_note: NEWS_EPISTEMIC_NOTE.to_owned(),
	})
}

/// Internal query used by [`news_for_query`] to check database budget and
/// per-query re-fetch cooldown before contacting upstream.
#[rpc::query(service = "atlas")]
pub async fn check_news_pull_through(cx: &rpc::QueryCx, query: String) -> rpc::Result<()> {
	let query_key = validate_news_query(&query).map_err(rpc::Error::invalid)?;
	check_news_pull_through_guard(cx.db(), &query_key)
		.await
		.map_err(rpc::Error::invalid)
}

/// Internal mutation used by [`news_for_query`] to commit fetched news items
/// and their coverage record inside one database transaction, enforcing the
/// pull-through item and database budget caps.
#[rpc::mutation(service = "atlas")]
pub async fn store_news_batch(
	cx: &rpc::MutationCx,
	query: String,
	from: DateTime<Utc>,
	to: DateTime<Utc>,
	items: Vec<UpsertNewsItemParams>,
	slices_executed: u32,
) -> rpc::Result<u64> {
	persist_pull_through_news_batch_in_tx(
		cx.tx(),
		&query,
		from,
		to,
		items,
		slices_executed as usize,
	)
	.await
	.map_err(rpc::Error::invalid)
}

/// Returns news items about `query` within `[from, to]`, bounded and paginated.
/// On first request for an uncollected window, fetches from the upstream news
/// source (GDELT DOC 2.0) and stores the links and metadata (never full text)
/// in the atlas; subsequent requests serve directly from SQLite with zero
/// network requests.
///
/// Bounded against unbounded upstream or storage growth:
/// - `query` must be 1..=120 chars with no control characters;
/// - `offset` must be <= 10,000 and `limit` is clamped to 1..=1,000;
/// - pull-through windows are capped at 14 days (and not beyond `now + 1 day`);
/// - at most 20 upstream pages (4 MiB each) and 5,000 items per pull-through call;
/// - at most 2 concurrent pull-through fetches, coalesced per normalized query;
/// - 300-second cooldown before an uncollected window for the same query may re-fetch;
/// - global stored news budget of 50,000 items.
///
/// **Epistemic caveat:** A news item's existence is evidence that something was
/// published, not that it happened.
#[rpc::action(service = "atlas")]
pub async fn news_for_query(
	cx: &rpc::ActionCx,
	query: String,
	from: DateTime<Utc>,
	to: DateTime<Utc>,
	#[serde(default)] limit: Option<u32>,
	#[serde(default)] offset: Option<u32>,
	#[serde(default)] runtime_key: Option<String>,
) -> rpc::Result<NewsPage> {
	validate_window(from, to)?;
	let query_key = validate_news_query(&query).map_err(rpc::Error::invalid)?;
	let _ = validate_offset(offset, NEWS_QUERY_MAX_OFFSET)?;

	let existing = cx
		.query(StoredNewsForQuery {
			query: query_key.clone(),
			from,
			to,
			limit,
			offset,
		})
		.await?;

	if existing.coverage.status == CoverageStatus::Collected {
		return Ok(existing);
	}

	validate_news_pull_through_window(from, to)?;

	let limiter = news_pull_through_limiter();
	let Ok(_permit) = limiter.active.try_acquire() else {
		return Err(rpc::Error::server(
			"atlas news pull-through service is busy; retry shortly",
		));
	};
	let _gate = limiter.gate(&query_key).lock().await;

	// Re-check local coverage after acquiring the per-query gate so concurrent
	// requests for the same uncollected query coalesce into one upstream fetch.
	let after_gate = cx
		.query(StoredNewsForQuery {
			query: query_key.clone(),
			from,
			to,
			limit,
			offset,
		})
		.await?;
	if after_gate.coverage.status == CoverageStatus::Collected {
		return Ok(after_gate);
	}

	cx.query(CheckNewsPullThrough {
		query: query_key.clone(),
	})
	.await?;

	let runtime = resolve_action_runtime(runtime_key.as_deref())?;
	let (items, slices_executed) = fetch_gdelt_window_articles_bounded(
		&runtime,
		&query,
		from,
		to,
		Some(NEWS_PULL_THROUGH_MAX_UPSTREAM_PAGES),
		Some(NEWS_PULL_THROUGH_MAX_ITEMS_PER_CALL),
	)
	.await
	.map_err(rpc::Error::server)?;

	cx.mutate(StoreNewsBatch {
		query: query_key.clone(),
		from,
		to,
		items,
		slices_executed: slices_executed as u32,
	})
	.await?;

	let mut page = cx
		.query(StoredNewsForQuery {
			query: query_key,
			from,
			to,
			limit,
			offset,
		})
		.await?;
	page.fetched_from_upstream = true;
	Ok(page)
}

/// Summarizes stored news coverage for `query` across `[from, to]`: items per
/// day, distinct publishers, raw article count alongside the heuristic count of
/// distinct near-copy story groups, and the groups themselves.
///
/// **Epistemic caveat:** A news item's existence is evidence that something was
/// published, not that it happened. Near-copy grouping is a heuristic and its
/// caveats are always returned alongside the counts.
#[rpc::query(service = "atlas")]
pub async fn news_summary(
	cx: &rpc::QueryCx,
	query: String,
	from: DateTime<Utc>,
	to: DateTime<Utc>,
) -> rpc::Result<NewsSummaryReport> {
	validate_window(from, to)?;
	let query_key = validate_news_query(&query).map_err(rpc::Error::invalid)?;

	let rows = AtlasNewsItem::query()
		.filter(|row| {
			row.query_key.eq(query_key.clone())
				& ((row.published_at.is_not_null()
					& row.published_at.gte(from)
					& row.published_at.lte(to))
					| (row.published_at.is_null()
						& row.first_seen_at.gte(from)
						& row.first_seen_at.lte(to)))
		})
		.order_by(|row| row.first_seen_at.asc())
		.all(cx.db())
		.await?;

	let mut slugs = BTreeSet::new();
	let mut items: Vec<NewsItemRecord> = Vec::with_capacity(rows.len());

	for row in rows {
		slugs.insert(row.source_slug.clone());
		items.push(news_row_to_record(row));
	}

	let slug_list: Vec<String> = slugs.into_iter().collect();
	let source_map = load_sources_by_slugs(cx.db(), &slug_list)
		.await
		.map_err(rpc::Error::server)?;

	let coverage = evaluate_news_coverage(cx.db(), &query_key, from, to, items.len())
		.await
		.map_err(rpc::Error::server)?;

	Ok(summarize_news_items(
		&query_key,
		from,
		to,
		&items,
		source_map.into_values().collect(),
		coverage,
	))
}

/// Enqueues a resumable background job to collect world events across `[from, to]`.
#[cfg_attr(
	feature = "service",
	expect(
		clippy::too_many_arguments,
		reason = "RPC mutation arguments map directly to the typed wire schema"
	)
)]
#[rpc::mutation(service = "atlas")]
pub async fn enqueue_events_ingest(
	cx: &rpc::MutationCx,
	from: DateTime<Utc>,
	to: DateTime<Utc>,
	#[serde(default)] lat: Option<f64>,
	#[serde(default)] lon: Option<f64>,
	#[serde(default)] radius_km: Option<f64>,
	#[serde(default)] min_magnitude: Option<f64>,
	#[serde(default)] sources: Option<Vec<String>>,
	#[serde(default)] runtime_key: Option<String>,
) -> rpc::Result<EnqueuedIngest> {
	validate_window(from, to)?;
	if let (Some(la), Some(lo), Some(rk)) = (lat, lon, radius_km) {
		validate_point_and_radius(la, lo, rk)?;
	} else if lat.is_some() || lon.is_some() || radius_km.is_some() {
		return Err(rpc::Error::invalid(
			"spatial filter requires all three of `lat`, `lon`, and `radius_km`",
		));
	}

	if let Some(ref list) = sources {
		for s in list {
			resolve_event_source_slug(s).map_err(rpc::Error::invalid)?;
		}
	}

	let job_id = cx
		.enqueue(IngestEventsJob {
			from,
			to,
			lat,
			lon,
			radius_km,
			min_magnitude,
			sources,
			runtime_key,
		})
		.await?;

	Ok(EnqueuedIngest {
		job_id: job_id.to_string(),
		source_slug: "atlas-events".to_owned(),
		layer: LAYER_EVENTS_PREFIX.to_owned(),
	})
}

/// Resumable background job collecting events source-by-source with persisted
/// checkpoints so a crash or failure resumes from the unfinished source.
#[cfg_attr(
	feature = "service",
	expect(
		clippy::too_many_arguments,
		reason = "background job fields map directly to the queued payload"
	)
)]
#[rpc::job(
	service = "atlas",
	queue = "ingest",
	retries = 5,
	backoff = exponential(2s, 2m),
	visible_to = everyone
)]
pub async fn ingest_events_job(
	cx: &rpc::JobCx,
	from: DateTime<Utc>,
	to: DateTime<Utc>,
	lat: Option<f64>,
	lon: Option<f64>,
	radius_km: Option<f64>,
	min_magnitude: Option<f64>,
	sources: Option<Vec<String>>,
	runtime_key: Option<String>,
) -> rpc::Result<u64> {
	let runtime = resolve_job_context_runtime(cx, runtime_key.as_deref())?;
	let area = match (lat, lon, radius_km) {
		(Some(la), Some(lo), Some(rk)) => {
			Some(UsgsRadiusFilter {
				lat: la,
				lon: lo,
				radius_km: rk,
			})
		}
		_ => None,
	};

	let slugs: Vec<String> = match sources {
		Some(list) if !list.is_empty() => {
			let mut out = Vec::new();
			for raw in list {
				let slug = resolve_event_source_slug(&raw).map_err(rpc::Error::invalid)?;
				if !out.iter().any(|s| s == slug) {
					out.push(slug.to_owned());
				}
			}
			out
		}
		_ => ALL_EVENT_SOURCES.iter().map(|s| (*s).to_owned()).collect(),
	};

	let total_steps = slugs.len().max(1);
	let mut total_written = 0_u64;

	for (idx, slug) in slugs.iter().enumerate() {
		let step_name = format!("events_source_{slug}");
		cx.progress(format!("Collecting {slug} ({}/{total_steps})", idx + 1));
		cx.progress_fraction(idx as f64 / total_steps as f64);

		let db = cx.db().clone();
		let runtime_clone = runtime.clone();
		let slug_owned = slug.clone();

		let written = cx
			.step(&step_name, async move || {
				let res = match slug_owned.as_str() {
					SOURCE_USGS_EARTHQUAKES => {
						ingest_usgs_events(&db, &runtime_clone, from, to, min_magnitude, area).await
					}
					SOURCE_NASA_EONET => ingest_eonet_events(&db, &runtime_clone, from, to).await,
					SOURCE_WIKIPEDIA_CURRENT_EVENTS => {
						ingest_wikipedia_events(&db, &runtime_clone, from, to).await
					}
					_ => Ok(0),
				};
				res.map_err(rpc::Error::retry)
			})
			.await?;

		total_written += written;
	}

	cx.progress("Event collection complete");
	cx.progress_fraction(1.0);
	Ok(total_written)
}

/// Enqueues a resumable background job to collect news items for `query` across `[from, to]`.
#[rpc::mutation(service = "atlas")]
pub async fn enqueue_news_ingest(
	cx: &rpc::MutationCx,
	query: String,
	from: DateTime<Utc>,
	to: DateTime<Utc>,
	#[serde(default)] runtime_key: Option<String>,
) -> rpc::Result<EnqueuedIngest> {
	validate_window(from, to)?;
	let query_key = validate_news_query(&query).map_err(rpc::Error::invalid)?;

	let job_id = cx
		.enqueue(IngestNewsJob {
			query,
			from,
			to,
			runtime_key,
		})
		.await?;

	Ok(EnqueuedIngest {
		job_id: job_id.to_string(),
		source_slug: SOURCE_GDELT_DOC.to_owned(),
		layer: news_coverage_layer(&query_key),
	})
}

/// Resumable background job collecting GDELT news slices day-by-day with
/// persisted checkpoints, then publishing all items and coverage together in
/// one database transaction so readers never observe partial state.
#[rpc::job(
	service = "atlas",
	queue = "ingest",
	retries = 5,
	backoff = exponential(6s, 2m),
	visible_to = everyone
)]
pub async fn ingest_news_job(
	cx: &rpc::JobCx,
	query: String,
	from: DateTime<Utc>,
	to: DateTime<Utc>,
	runtime_key: Option<String>,
) -> rpc::Result<u64> {
	let runtime = resolve_job_context_runtime(cx, runtime_key.as_deref())?;
	let slices = plan_gdelt_day_slices(from, to);
	let total = slices.len().max(1);

	for (idx, slice) in slices.iter().enumerate() {
		let step_name = slice.step_name(idx);
		cx.progress(format!("Fetching {step_name} ({}/{total})", idx + 1));
		cx.progress_fraction(idx as f64 / (total + 1) as f64);

		let runtime_clone = runtime.clone();
		let query_clone = query.clone();
		let slice_copy = *slice;

		cx.step(&step_name, async move || {
			fetch_gdelt_slice_articles(&runtime_clone, &query_clone, slice_copy)
				.await
				.map(|(articles, ..)| articles.len() as u64)
				.map_err(rpc::Error::retry)
		})
		.await?;
	}

	cx.progress("Publishing news window atomically");
	let db = cx.db().clone();
	let runtime_pub = runtime.clone();
	let query_pub = query.clone();
	let total_written = cx
		.step("publish_news_window", async move || {
			ingest_news_window(&db, &runtime_pub, &query_pub, from, to, false)
				.await
				.map(|summary| summary.items_written)
				.map_err(rpc::Error::server)
		})
		.await?;

	cx.progress("News collection complete");
	cx.progress_fraction(1.0);
	Ok(total_written)
}

#[cfg(feature = "service")]
fn validate_window(from: DateTime<Utc>, to: DateTime<Utc>) -> rpc::Result<()> {
	if to < from {
		return Err(rpc::Error::invalid(
			"window end `to` must be greater than or equal to `from`",
		));
	}
	Ok(())
}

#[cfg(feature = "service")]
fn validate_offset(offset: Option<u32>, max_offset: u32) -> rpc::Result<u32> {
	let value = offset.unwrap_or(0);
	if value > max_offset {
		return Err(rpc::Error::invalid(format!(
			"`offset` must be at most {max_offset}"
		)));
	}
	Ok(value)
}

#[cfg(feature = "service")]
fn validate_news_pull_through_window(from: DateTime<Utc>, to: DateTime<Utc>) -> rpc::Result<()> {
	let max_span = Duration::days(NEWS_PULL_THROUGH_MAX_WINDOW_DAYS);
	if to - from > max_span {
		return Err(rpc::Error::invalid(format!(
			"pull-through news window exceeds the {NEWS_PULL_THROUGH_MAX_WINDOW_DAYS}-day limit; collect longer spans with a background job or CLI"
		)));
	}
	let max_future = Utc::now() + Duration::days(1);
	if to > max_future {
		return Err(rpc::Error::invalid(
			"pull-through news window end `to` must not be more than 1 day in the future",
		));
	}
	Ok(())
}

#[cfg(feature = "service")]
fn validate_point_and_radius(lat: f64, lon: f64, radius_km: f64) -> rpc::Result<()> {
	if !lat.is_finite() || !(-90.0..=90.0).contains(&lat) {
		return Err(rpc::Error::invalid("`lat` must be finite and in -90..=90"));
	}
	if !lon.is_finite() || !(-180.0..=180.0).contains(&lon) {
		return Err(rpc::Error::invalid(
			"`lon` must be finite and in -180..=180",
		));
	}
	if !radius_km.is_finite() || radius_km <= 0.0 || radius_km > MAX_EVENT_RADIUS_KM {
		return Err(rpc::Error::invalid(format!(
			"`radius_km` must be finite and in (0, {MAX_EVENT_RADIUS_KM}]"
		)));
	}
	Ok(())
}

#[cfg(feature = "service")]
fn resolve_action_runtime(runtime_key: Option<&str>) -> rpc::Result<ContextRuntime> {
	if let Some(key) = runtime_key
		&& let Some(rt) = lookup_context_runtime(key)
	{
		return Ok(rt);
	}
	ContextRuntime::new_default().map_err(rpc::Error::server)
}

#[cfg(feature = "service")]
fn resolve_job_context_runtime(
	cx: &rpc::JobCx,
	runtime_key: Option<&str>,
) -> rpc::Result<ContextRuntime> {
	if let Some(key) = runtime_key
		&& let Some(rt) = lookup_context_runtime(key)
	{
		return Ok(rt);
	}
	if let Some(rt) = cx.state::<ContextRuntime>() {
		return Ok(rt.clone());
	}
	if let Some(atlas_rt) = cx.state::<AtlasRuntime>() {
		return Ok(ContextRuntime::from_http(atlas_rt.http.clone()));
	}
	ContextRuntime::new_default().map_err(rpc::Error::server)
}
