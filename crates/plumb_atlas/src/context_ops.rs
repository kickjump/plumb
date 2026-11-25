//! Read-only atlas queries for observed events and indexed news.

#![expect(
	missing_docs,
	reason = "leptoskit_rpc operation macros generate argument structs without per-field docstrings"
)]
#![cfg_attr(
	feature = "service",
	expect(
		clippy::missing_errors_doc,
		reason = "RPC queries report database and validation errors"
	)
)]

#[cfg(feature = "service")]
use std::collections::BTreeMap;
#[cfg(feature = "service")]
use std::collections::BTreeSet;

use chrono::DateTime;
use chrono::Utc;
#[cfg(feature = "service")]
use leptoskit_db::Read;
#[cfg(feature = "service")]
use leptoskit_db::geo::Geography;
#[cfg(feature = "service")]
use leptoskit_db::geo::Meters;
#[cfg(feature = "service")]
use leptoskit_db::geo::Point;
use leptoskit_rpc as rpc;

#[cfg(feature = "service")]
use crate::context_ingest::context_revision;
#[cfg(feature = "service")]
use crate::context_ingest::evaluate_events_coverage;
#[cfg(feature = "service")]
use crate::context_ingest::evaluate_news_coverage;
#[cfg(feature = "service")]
use crate::context_ingest::event_row_to_record;
#[cfg(feature = "service")]
use crate::context_ingest::news_row_to_record;
#[cfg(feature = "service")]
use crate::context_ingest::resolve_event_source_slug;
#[cfg(feature = "service")]
use crate::context_ingest::stored_events;
#[cfg(feature = "service")]
use crate::context_ingest::stored_gdelt_links;
#[cfg(feature = "service")]
use crate::context_ingest::validate_news_query;
#[cfg(feature = "service")]
use crate::context_ingest::verify_context_revision;
#[cfg(feature = "service")]
use crate::events::EVENT_QUERY_DEFAULT_LIMIT;
#[cfg(feature = "service")]
use crate::events::EVENT_QUERY_MAX_LIMIT;
#[cfg(feature = "service")]
use crate::events::EVENT_SOURCE_NOTE;
use crate::events::EventCursor;
#[cfg(feature = "service")]
use crate::events::EventDayCount;
use crate::events::EventKind;
use crate::events::EventTimeline;
use crate::events::EventsPage;
#[cfg(feature = "service")]
use crate::events::NEWS_EPISTEMIC_NOTE;
#[cfg(feature = "service")]
use crate::events::NEWS_QUERY_DEFAULT_LIMIT;
#[cfg(feature = "service")]
use crate::events::NEWS_QUERY_MAX_LIMIT;
#[cfg(feature = "service")]
use crate::events::NearbyEvent;
use crate::events::NewsCursor;
use crate::events::NewsPage;
use crate::events::NewsSummary as NewsSummaryReport;
#[cfg(feature = "service")]
use crate::events::WindowCoverage;
#[cfg(feature = "service")]
use crate::events::validate_context_window;
#[cfg(feature = "service")]
use crate::ingest::load_sources_by_slugs;
#[cfg(feature = "service")]
use crate::schema::AtlasEvent;
#[cfg(feature = "service")]
use crate::usgs::UsgsRadiusFilter;

/// Maximum allowed radius in kilometres for spatial event queries (covers the entire globe).
pub const MAX_EVENT_RADIUS_KM: f64 = 20_050.0;

/// Returns observations by indexed point and inclusive UTC time window.
///
/// Continue the same query with the returned cursor. Each record says
/// whether its point is an epicentre, a hazard point or a place hint.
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
	#[serde(default)] after: Option<EventCursor>,
) -> rpc::Result<EventsPage> {
	validate_point_and_radius(lat, lon, radius_km)?;
	validate_window(from, to)?;
	let source = source
		.as_deref()
		.map(resolve_event_source_slug)
		.transpose()
		.map_err(rpc::Error::invalid)?;
	let area = UsgsRadiusFilter {
		lat,
		lon,
		radius_km,
	};
	let revision = context_revision(cx.db()).await?;
	if after
		.as_ref()
		.is_some_and(|cursor| cursor.revision != revision)
	{
		return Err(rpc::Error::invalid(
			"Atlas collection changed. Restart from the first page.",
		));
	}
	let coverage = evaluate_events_coverage(cx.db(), from, to, Some(area), source, min_magnitude)
		.await
		.map_err(rpc::Error::server)?;

	let limit = limit
		.unwrap_or(EVENT_QUERY_DEFAULT_LIMIT)
		.clamp(1, EVENT_QUERY_MAX_LIMIT);
	let here = Geography(Point::new(lon, lat));
	let radius_m = radius_km * 1_000.0;
	let kind_strings: Option<Vec<String>> = kinds
		.filter(|k| !k.is_empty())
		.map(|list| list.into_iter().map(|k| k.as_str().to_owned()).collect());

	let rows = stored_events()
		.filter(|row| {
			let mut expr = row.location.within_distance(&here, Meters(radius_m))
				& row.occurred_at.gte(from)
				& row.occurred_at.lte(to);

			if let Some(ref ks) = kind_strings {
				expr = expr & row.kind.in_list(ks.clone());
			}
			if let Some(src) = source {
				expr = expr & row.source_slug.eq(src.to_owned());
			}
			if let Some(mag) = min_magnitude {
				expr = expr & row.magnitude.gte(mag);
			}
			if let Some(cursor) = &after {
				let distance = || row.location.distance_to(&here);
				expr = expr
					& (distance().gt(cursor.distance_m)
						| (distance().gte(cursor.distance_m)
							& distance().lte(cursor.distance_m)
							& (row.occurred_at.lt(cursor.indexed_at)
								| (row.occurred_at.eq(cursor.indexed_at)
									& row.event_key.gt(cursor.event_key.clone())))));
			}
			expr
		})
		.nearest(|row| row.location, &here)
		.order_by(|row| row.occurred_at.desc())
		.order_by(|row| row.event_key.asc())
		.with_distance()
		.limit(u64::from(limit) + 1)
		.all(cx.db())
		.await?;

	shape_nearby_page(cx.db(), rows, limit, revision, coverage).await
}

#[cfg(feature = "service")]
async fn shape_nearby_page(
	db: &impl Read,
	mut rows: Vec<(AtlasEvent, Meters)>,
	limit: u32,
	revision: u64,
	coverage: WindowCoverage,
) -> rpc::Result<EventsPage> {
	let has_more = rows.len() > limit as usize;
	rows.truncate(limit as usize);
	let next = rows.last().filter(|_| has_more).map(|(row, distance)| {
		EventCursor {
			distance_m: distance.0,
			indexed_at: row.occurred_at,
			event_key: row.event_key.clone(),
			revision,
		}
	});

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
	let source_map = load_sources_by_slugs(db, &slug_list)
		.await
		.map_err(rpc::Error::server)?;

	verify_context_revision(db, revision)
		.await
		.map_err(rpc::Error::server)?;
	Ok(EventsPage {
		items,
		limit,
		has_more,
		next,
		sources: source_map.into_values().collect(),
		coverage,
		source_note: EVENT_SOURCE_NOTE.to_owned(),
	})
}

/// Returns observation counts per UTC day broken down by kind for the inclusive window
/// `[from, to]`, optionally restricted to a distance from `(lat, lon)`, specific
/// kinds, a single source, or a minimum magnitude.
///
/// Coverage describes the state of each catalogue for the requested scope.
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
	let source = source
		.as_deref()
		.map(resolve_event_source_slug)
		.transpose()
		.map_err(rpc::Error::invalid)?;

	let spatial = match (lat, lon, radius_km) {
		(Some(la), Some(lo), Some(rk)) => {
			validate_point_and_radius(la, lo, rk)?;
			Some(UsgsRadiusFilter {
				lat: la,
				lon: lo,
				radius_km: rk,
			})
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

	let revision = context_revision(cx.db()).await?;
	let coverage = evaluate_events_coverage(cx.db(), from, to, spatial, source, min_magnitude)
		.await
		.map_err(rpc::Error::server)?;

	let rows = stored_events()
		.filter(|row| {
			let mut expr = row.occurred_at.gte(from) & row.occurred_at.lte(to);

			if let Some(area) = spatial {
				let here = Geography(Point::new(area.lon, area.lat));
				expr = expr
					& row
						.location
						.within_distance(&here, Meters(area.radius_km * 1_000.0));
			}
			if let Some(ref ks) = kind_strings {
				expr = expr & row.kind.in_list(ks.clone());
			}
			if let Some(src) = source {
				expr = expr & row.source_slug.eq(src.to_owned());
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

	verify_context_revision(cx.db(), revision)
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
		source_note: EVENT_SOURCE_NOTE.to_owned(),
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

/// Reads GDELT links by first-seen date. Continue with the returned cursor.
#[rpc::query(service = "atlas")]
pub async fn stored_news_for_query(
	cx: &rpc::QueryCx,
	query: String,
	from: DateTime<Utc>,
	to: DateTime<Utc>,
	#[serde(default)] limit: Option<u32>,
	#[serde(default)] after: Option<NewsCursor>,
) -> rpc::Result<NewsPage> {
	validate_window(from, to)?;
	let query_key = validate_news_query(&query).map_err(rpc::Error::invalid)?;
	let revision = context_revision(cx.db()).await?;
	if after
		.as_ref()
		.is_some_and(|cursor| cursor.revision != revision)
	{
		return Err(rpc::Error::invalid(
			"Atlas collection changed. Restart from the first page.",
		));
	}
	let coverage = evaluate_news_coverage(cx.db(), &query_key, from, to)
		.await
		.map_err(rpc::Error::server)?;

	let limit = limit
		.unwrap_or(NEWS_QUERY_DEFAULT_LIMIT)
		.clamp(1, NEWS_QUERY_MAX_LIMIT);

	let mut query = stored_gdelt_links(&query_key, from, to);
	if let Some(cursor) = after {
		query = query.filter(|row| {
			row.first_seen_at.lt(cursor.first_seen_at)
				| (row.first_seen_at.eq(cursor.first_seen_at) & row.item_key.gt(cursor.item_key))
		});
	}
	let mut rows = query
		.order_by(|row| row.first_seen_at.desc())
		.order_by(|row| row.item_key.asc())
		.limit(u64::from(limit) + 1)
		.all(cx.db())
		.await?;

	let has_more = rows.len() > limit as usize;
	rows.truncate(limit as usize);
	let next = rows.last().filter(|_| has_more).map(|row| {
		NewsCursor {
			first_seen_at: row.first_seen_at,
			item_key: row.item_key.clone(),
			revision,
		}
	});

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

	verify_context_revision(cx.db(), revision)
		.await
		.map_err(rpc::Error::server)?;
	Ok(NewsPage {
		query: query_key,
		from,
		to,
		items,
		limit,
		has_more,
		next,
		sources: source_map.into_values().collect(),
		coverage,
		epistemic_note: NEWS_EPISTEMIC_NOTE.to_owned(),
	})
}

/// Summarizes indexed links, domains, first-seen days and headline clusters.
#[rpc::query(service = "atlas")]
pub async fn news_summary(
	cx: &rpc::QueryCx,
	query: String,
	from: DateTime<Utc>,
	to: DateTime<Utc>,
) -> rpc::Result<NewsSummaryReport> {
	validate_window(from, to)?;
	let query_key = validate_news_query(&query).map_err(rpc::Error::invalid)?;

	crate::context_ingest::read_news_summary(cx.db(), &query_key, from, to)
		.await
		.map_err(rpc::Error::server)
}

#[cfg(feature = "service")]
fn validate_window(from: DateTime<Utc>, to: DateTime<Utc>) -> rpc::Result<()> {
	validate_context_window(from, to).map_err(rpc::Error::invalid)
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
