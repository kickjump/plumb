//! CLI subcommands for world events and news coverage under `cargo xtask atlas`.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::str::FromStr;
use std::time::Instant;

use chrono::DateTime;
use chrono::NaiveDate;
use chrono::Utc;
use leptoskit_db::Db;
use leptoskit_db::geo::Geography;
use leptoskit_db::geo::Meters;
use leptoskit_db::geo::Point;
use plumb_atlas::context_ingest::ContextRuntime;
use plumb_atlas::context_ingest::context_revision;
use plumb_atlas::context_ingest::evaluate_events_coverage;
use plumb_atlas::context_ingest::evaluate_news_coverage;
use plumb_atlas::context_ingest::event_row_to_record;
use plumb_atlas::context_ingest::ingest_events_window;
use plumb_atlas::context_ingest::ingest_news_window;
use plumb_atlas::context_ingest::news_row_to_record;
use plumb_atlas::context_ingest::read_news_summary;
use plumb_atlas::context_ingest::resolve_event_source_slug;
use plumb_atlas::context_ingest::stored_events;
use plumb_atlas::context_ingest::stored_gdelt_links;
use plumb_atlas::context_ingest::validate_news_query;
use plumb_atlas::context_ingest::verify_context_revision;
use plumb_atlas::events::EVENT_QUERY_DEFAULT_LIMIT;
use plumb_atlas::events::EVENT_QUERY_MAX_LIMIT;
use plumb_atlas::events::EVENT_SOURCE_NOTE;
use plumb_atlas::events::EventKind;
use plumb_atlas::events::NEWS_EPISTEMIC_NOTE;
use plumb_atlas::events::NEWS_QUERY_DEFAULT_LIMIT;
use plumb_atlas::events::NEWS_QUERY_MAX_LIMIT;
use plumb_atlas::events::WindowCoverage;
use plumb_atlas::events::validate_context_window;
use plumb_atlas::schema::AtlasEvent;
use plumb_atlas::usgs::UsgsRadiusFilter;

/// Dispatches event and news subcommands. Returns `Ok(true)` if handled.
pub async fn dispatch(
	subcommand: &str,
	db: &Db,
	db_path: &Path,
	flags: &BTreeMap<String, String>,
) -> Result<bool, String> {
	let allowed: &[&str] = match subcommand {
		"collect-events" => {
			&[
				"lat",
				"lon",
				"radius-km",
				"min-mag",
				"sources",
				"offline",
				"force",
			]
		}
		"events" => {
			&[
				"lat",
				"lon",
				"radius-km",
				"kinds",
				"source",
				"min-mag",
				"order",
				"limit",
				"offset",
			]
		}
		"event-timeline" => &["lat", "lon", "radius-km", "kinds", "source", "min-mag"],
		"collect-news" => &["query", "offline", "force"],
		"news" => &["query", "limit", "offset"],
		"news-summary" => &["query", "top"],
		_ => return Ok(false),
	};
	for flag in flags.keys() {
		if !matches!(flag.as_str(), "from" | "to" | "db") && !allowed.contains(&flag.as_str()) {
			return Err(format!(
				"unknown option `--{flag}` for `atlas {subcommand}`"
			));
		}
	}
	if parse_bool_flag(flags, "force") && parse_bool_flag(flags, "offline") {
		return Err(
			"`--force` requires fetching and cannot be combined with `--offline`".to_owned(),
		);
	}

	match subcommand {
		"collect-events" => cmd_collect_events(db, db_path, flags).await.map(|()| true),
		"events" => cmd_events(db, db_path, flags).await.map(|()| true),
		"event-timeline" => cmd_event_timeline(db, db_path, flags).await.map(|()| true),
		"collect-news" => cmd_collect_news(db, db_path, flags).await.map(|()| true),
		"news" => cmd_news(db, db_path, flags).await.map(|()| true),
		"news-summary" => cmd_news_summary(db, db_path, flags).await.map(|()| true),
		_ => Ok(false),
	}
}

async fn cmd_collect_events(
	db: &Db,
	db_path: &Path,
	flags: &BTreeMap<String, String>,
) -> Result<(), String> {
	let from = parse_timestamp_start(require_flag(flags, "from")?)?;
	let to = parse_timestamp_end(require_flag(flags, "to")?)?;
	validate_context_window(from, to)?;

	let area = parse_optional_area(flags)?;
	let min_magnitude = parse_optional_f64(flags, "min-mag")?;
	let sources = flags.get("sources").map(|raw| {
		raw.split(',')
			.map(str::trim)
			.filter(|s| !s.is_empty())
			.map(str::to_owned)
			.collect::<Vec<_>>()
	});

	let mut runtime = ContextRuntime::new_default()?;
	if parse_bool_flag(flags, "offline") {
		runtime.http = runtime.http.offline();
	} else if parse_bool_flag(flags, "force") {
		runtime.http = runtime.http.refreshing_gets();
	}
	let started = Instant::now();
	let summary = ingest_events_window(
		db,
		&runtime,
		from,
		to,
		area,
		min_magnitude,
		sources.as_deref(),
	)
	.await?;
	let db_bytes = fs::metadata(db_path).map_or(0, |m| m.len());

	println!(
		"event collection ({} .. {}): {} record(s), {} source(s) attempted, network_requests={}, elapsed={:.2}s, db_bytes={db_bytes}",
		from.to_rfc3339(),
		to.to_rfc3339(),
		summary.events_written,
		summary.steps_executed,
		runtime.http.network_request_count(),
		started.elapsed().as_secs_f64(),
	);
	for (slug, count) in summary.by_source {
		println!("  {slug}: {count}");
		let coverage =
			evaluate_events_coverage(db, from, to, area, Some(&slug), min_magnitude).await?;
		print_coverage(&coverage);
	}
	if !summary.source_errors.is_empty() {
		for (slug, error) in summary.source_errors {
			eprintln!("  {slug}: collection failed — {error}");
		}
		return Err("One or more event sources failed".to_owned());
	}
	Ok(())
}

async fn cmd_events(
	db: &Db,
	db_path: &Path,
	flags: &BTreeMap<String, String>,
) -> Result<(), String> {
	let from = parse_timestamp_start(require_flag(flags, "from")?)?;
	let to = parse_timestamp_end(require_flag(flags, "to")?)?;
	validate_context_window(from, to)?;

	let area = parse_optional_area(flags)?;
	let min_magnitude = parse_optional_f64(flags, "min-mag")?;
	let source_filter = flags
		.get("source")
		.map(|source| resolve_event_source_slug(source))
		.transpose()?;
	let kinds = parse_optional_kinds(flags)?;
	let limit = parse_optional_u32(flags, "limit")?
		.unwrap_or(EVENT_QUERY_DEFAULT_LIMIT)
		.clamp(1, EVENT_QUERY_MAX_LIMIT);
	let offset = parse_optional_u32(flags, "offset")?.unwrap_or(0);
	let order_mode = flags.get("order").map_or("default", String::as_str);

	let kind_strings: Option<Vec<String>> = kinds
		.as_ref()
		.filter(|k| !k.is_empty())
		.map(|list| list.iter().map(|k| k.as_str().to_owned()).collect());

	let revision = context_revision(db)
		.await
		.map_err(|error| error.to_string())?;
	let coverage =
		evaluate_events_coverage(db, from, to, area, source_filter, min_magnitude).await?;
	let started = Instant::now();
	let mut rows_with_dist = query_events_rows(
		db,
		from,
		to,
		area,
		kind_strings.as_deref(),
		source_filter,
		min_magnitude,
	)
	.await?;
	verify_context_revision(db, revision).await?;
	let query_ms = started.elapsed().as_secs_f64() * 1000.0;

	if order_mode == "magnitude" {
		rows_with_dist.sort_by(|a, b| {
			let ma = a.0.magnitude.unwrap_or(f64::NEG_INFINITY);
			let mb = b.0.magnitude.unwrap_or(f64::NEG_INFINITY);
			mb.total_cmp(&ma)
				.then_with(|| b.0.occurred_at.cmp(&a.0.occurred_at))
		});
	} else if order_mode == "time" {
		rows_with_dist.sort_by_key(|a| std::cmp::Reverse(a.0.occurred_at));
	}

	let total_matched = rows_with_dist.len();
	let mut by_kind: BTreeMap<String, u64> = BTreeMap::new();
	let mut by_source: BTreeMap<String, u64> = BTreeMap::new();
	for (row, _) in &rows_with_dist {
		*by_kind.entry(row.kind.clone()).or_default() += 1;
		*by_source.entry(row.source_slug.clone()).or_default() += 1;
	}

	let db_bytes = fs::metadata(db_path).map_or(0, |m| m.len());
	println!(
		"events ({} .. {}): total={total_matched}, coverage={:?}, query_ms={query_ms:.2}, db_bytes={db_bytes}",
		from.to_rfc3339(),
		to.to_rfc3339(),
		coverage.status,
	);
	print_coverage(&coverage);
	print_counts("by_kind", &by_kind);
	print_counts("by_source", &by_source);

	let start_idx = (offset as usize).min(rows_with_dist.len());
	let end_idx = start_idx
		.saturating_add(limit as usize)
		.min(rows_with_dist.len());
	let has_more = end_idx < rows_with_dist.len();
	println!("  showing {start_idx}..{end_idx} of {total_matched} (has_more={has_more}):");

	for (row, dist_km) in rows_with_dist
		.into_iter()
		.skip(start_idx)
		.take(limit as usize)
	{
		print_event_row(row, dist_km)?;
	}

	Ok(())
}

async fn query_events_rows(
	db: &Db,
	from: DateTime<Utc>,
	to: DateTime<Utc>,
	area: Option<UsgsRadiusFilter>,
	kind_strings: Option<&[String]>,
	source_filter: Option<&str>,
	min_magnitude: Option<f64>,
) -> Result<Vec<(AtlasEvent, Option<f64>)>, String> {
	let ks_owned = kind_strings.map(<[String]>::to_vec);
	let src_owned = source_filter.map(str::to_owned);

	if let Some(filter) = area {
		let here = Geography(Point::new(filter.lon, filter.lat));
		let radius_m = filter.radius_km * 1_000.0;
		let rows = stored_events()
			.filter(|row| {
				let mut expr = row.location.within_distance(&here, Meters(radius_m))
					& row.occurred_at.gte(from)
					& row.occurred_at.lte(to);
				if let Some(ref ks) = ks_owned {
					expr = expr & row.kind.in_list(ks.clone());
				}
				if let Some(ref src) = src_owned {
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
			.all(db)
			.await
			.map_err(|e| format!("events query failed: {e}"))?;
		Ok(rows
			.into_iter()
			.map(|(row, dist)| (row, Some(dist.0 / 1_000.0)))
			.collect())
	} else {
		let rows = stored_events()
			.filter(|row| {
				let mut expr = row.occurred_at.gte(from) & row.occurred_at.lte(to);
				if let Some(ref ks) = ks_owned {
					expr = expr & row.kind.in_list(ks.clone());
				}
				if let Some(ref src) = src_owned {
					expr = expr & row.source_slug.eq(src.clone());
				}
				if let Some(mag) = min_magnitude {
					expr = expr & row.magnitude.gte(mag);
				}
				expr
			})
			.order_by(|row| row.occurred_at.desc())
			.all(db)
			.await
			.map_err(|e| format!("events query failed: {e}"))?;
		Ok(rows.into_iter().map(|row| (row, None)).collect())
	}
}

fn print_counts(label: &str, counts: &BTreeMap<String, u64>) {
	if !counts.is_empty() {
		println!("  {label}:");
		for (k, c) in counts {
			println!("    {k}: {c}");
		}
	}
}

fn print_event_row(row: AtlasEvent, dist_km: Option<f64>) -> Result<(), String> {
	let ev = event_row_to_record(row)?;
	let dist_str = dist_km.map_or_else(String::new, |d| format!(" | {d:.1} km"));
	let mag_str = ev.magnitude.map_or_else(String::new, |m| {
		format!(
			" | {m:.2} {}",
			ev.magnitude_unit.as_deref().unwrap_or("mag")
		)
	});
	let place_str = ev
		.place_label
		.as_deref()
		.map_or_else(String::new, |p| format!(" | {p}"));
	println!(
		"    [{} {:?}, {:?}] {} ({}, point {:?}){} {} {} — {}",
		ev.indexed_at.to_rfc3339(),
		ev.time_basis,
		ev.time_precision,
		ev.kind,
		ev.source_slug,
		ev.point_basis,
		dist_str,
		mag_str,
		place_str,
		ev.title,
	);
	if let Some(attribution) = ev.attribution {
		println!(
			"      {} · {} · {} · {}",
			attribution.credit,
			attribution.source_page,
			attribution.licence_url,
			attribution.changes,
		);
	}
	Ok(())
}

async fn cmd_event_timeline(
	db: &Db,
	db_path: &Path,
	flags: &BTreeMap<String, String>,
) -> Result<(), String> {
	let from = parse_timestamp_start(require_flag(flags, "from")?)?;
	let to = parse_timestamp_end(require_flag(flags, "to")?)?;
	validate_context_window(from, to)?;

	let area = parse_optional_area(flags)?;
	let min_magnitude = parse_optional_f64(flags, "min-mag")?;
	let source_filter = flags
		.get("source")
		.map(|source| resolve_event_source_slug(source))
		.transpose()?;
	let kinds = parse_optional_kinds(flags)?;
	let kind_strings: Option<Vec<String>> = kinds
		.as_ref()
		.filter(|k| !k.is_empty())
		.map(|list| list.iter().map(|k| k.as_str().to_owned()).collect());

	let revision = context_revision(db)
		.await
		.map_err(|error| error.to_string())?;
	let coverage =
		evaluate_events_coverage(db, from, to, area, source_filter, min_magnitude).await?;
	let started = Instant::now();
	let rows = stored_events()
		.filter(|row| {
			let mut expr = row.occurred_at.gte(from) & row.occurred_at.lte(to);
			if let Some(filter) = area {
				let here = Geography(Point::new(filter.lon, filter.lat));
				expr = expr
					& row
						.location
						.within_distance(&here, Meters(filter.radius_km * 1_000.0));
			}
			if let Some(ref ks) = kind_strings {
				expr = expr & row.kind.in_list(ks.clone());
			}
			if let Some(src) = source_filter {
				expr = expr & row.source_slug.eq(src.to_owned());
			}
			if let Some(mag) = min_magnitude {
				expr = expr & row.magnitude.gte(mag);
			}
			expr
		})
		.order_by(|row| row.occurred_at.asc())
		.all(db)
		.await
		.map_err(|e| format!("event timeline query failed: {e}"))?;
	verify_context_revision(db, revision).await?;
	let query_ms = started.elapsed().as_secs_f64() * 1000.0;

	let mut by_day: BTreeMap<String, BTreeMap<String, u64>> = BTreeMap::new();
	let mut by_kind: BTreeMap<String, u64> = BTreeMap::new();
	let mut by_source: BTreeMap<String, u64> = BTreeMap::new();
	let mut by_kind_and_source: BTreeMap<String, u64> = BTreeMap::new();
	for row in &rows {
		let day = row.occurred_at.format("%Y-%m-%d").to_string();
		*by_day
			.entry(day)
			.or_default()
			.entry(row.kind.clone())
			.or_default() += 1;
		*by_kind.entry(row.kind.clone()).or_default() += 1;
		*by_source.entry(row.source_slug.clone()).or_default() += 1;
		*by_kind_and_source
			.entry(format!("{} / {}", row.kind, row.source_slug))
			.or_default() += 1;
	}

	let db_bytes = fs::metadata(db_path).map_or(0, |m| m.len());
	println!(
		"event-timeline ({} .. {}): total={}, coverage={:?}, query_ms={query_ms:.2}, db_bytes={db_bytes}",
		from.to_rfc3339(),
		to.to_rfc3339(),
		rows.len(),
		coverage.status,
	);
	print_coverage(&coverage);
	println!("  {EVENT_SOURCE_NOTE}");
	print_counts("by_kind_and_source", &by_kind_and_source);
	println!("  by_day:");
	for (day, counts) in by_day {
		let total: u64 = counts.values().sum();
		let breakdown: Vec<String> = counts.iter().map(|(k, v)| format!("{k}={v}")).collect();
		println!("    {day}: {total} ({})", breakdown.join(", "));
	}
	println!("  by_kind:");
	for (k, c) in by_kind {
		println!("    {k}: {c}");
	}
	println!("  by_source:");
	for (s, c) in by_source {
		println!("    {s}: {c}");
	}
	Ok(())
}

async fn cmd_collect_news(
	db: &Db,
	db_path: &Path,
	flags: &BTreeMap<String, String>,
) -> Result<(), String> {
	let query = require_flag(flags, "query")?;
	let from = parse_timestamp_start(require_flag(flags, "from")?)?;
	let to = parse_timestamp_end(require_flag(flags, "to")?)?;
	validate_context_window(from, to)?;

	let force = parse_bool_flag(flags, "force");

	let mut runtime = ContextRuntime::new_default()?;
	if parse_bool_flag(flags, "offline") {
		runtime.http = runtime.http.offline();
	}
	let started = Instant::now();
	let summary = ingest_news_window(db, &runtime, query, from, to, !force).await?;
	let db_bytes = fs::metadata(db_path).map_or(0, |m| m.len());

	println!(
		"collected news query=`{}` ({} .. {}): items_written={}, slices={}, already_covered={}, network_requests={}, elapsed={:.2}s, db_bytes={db_bytes}",
		summary.query_key,
		from.to_rfc3339(),
		to.to_rfc3339(),
		summary.items_written,
		summary.slices_executed,
		summary.already_covered,
		runtime.http.network_request_count(),
		started.elapsed().as_secs_f64(),
	);
	Ok(())
}

async fn cmd_news(db: &Db, db_path: &Path, flags: &BTreeMap<String, String>) -> Result<(), String> {
	let query_key = validate_news_query(require_flag(flags, "query")?)?;
	let from = parse_timestamp_start(require_flag(flags, "from")?)?;
	let to = parse_timestamp_end(require_flag(flags, "to")?)?;
	validate_context_window(from, to)?;

	let limit = parse_optional_u32(flags, "limit")?
		.unwrap_or(NEWS_QUERY_DEFAULT_LIMIT)
		.clamp(1, NEWS_QUERY_MAX_LIMIT);
	let offset = parse_optional_u32(flags, "offset")?.unwrap_or(0);

	let started = Instant::now();
	let revision = context_revision(db)
		.await
		.map_err(|error| error.to_string())?;
	let coverage = evaluate_news_coverage(db, &query_key, from, to).await?;
	let mut rows = stored_gdelt_links(&query_key, from, to)
		.order_by(|row| row.first_seen_at.desc())
		.order_by(|row| row.item_key.asc())
		.limit(u64::from(limit) + 1)
		.offset(u64::from(offset))
		.all(db)
		.await
		.map_err(|error| format!("news query failed: {error}"))?;
	verify_context_revision(db, revision).await?;
	let query_ms = started.elapsed().as_secs_f64() * 1000.0;

	let has_more = rows.len() > limit as usize;
	rows.truncate(limit as usize);
	let db_bytes = fs::metadata(db_path).map_or(0, |metadata| metadata.len());
	println!(
		"news query=`{query_key}` ({} .. {}): indexed_links_shown={}, has_more={has_more}, coverage={:?}, query_ms={query_ms:.2}, db_bytes={db_bytes}",
		from.to_rfc3339(),
		to.to_rfc3339(),
		rows.len(),
		coverage.status,
	);
	println!("  {NEWS_EPISTEMIC_NOTE}");
	print_coverage(&coverage);

	for row in rows {
		let item = news_row_to_record(row);
		println!(
			"  [first seen {}] {} ({}, {}) — {}\n    {}",
			item.first_seen_at.to_rfc3339(),
			item.publisher,
			item.publisher_country.as_deref().unwrap_or("-"),
			item.language.as_deref().unwrap_or("-"),
			item.title,
			item.url,
		);
	}
	Ok(())
}

async fn cmd_news_summary(
	db: &Db,
	db_path: &Path,
	flags: &BTreeMap<String, String>,
) -> Result<(), String> {
	let query_key = validate_news_query(require_flag(flags, "query")?)?;
	let from = parse_timestamp_start(require_flag(flags, "from")?)?;
	let to = parse_timestamp_end(require_flag(flags, "to")?)?;
	validate_context_window(from, to)?;

	let top = parse_optional_u32(flags, "top")?.unwrap_or(10) as usize;
	let started = Instant::now();
	let summary = read_news_summary(db, &query_key, from, to).await?;
	let query_ms = started.elapsed().as_secs_f64() * 1000.0;
	let db_bytes = fs::metadata(db_path).map_or(0, |metadata| metadata.len());

	println!(
		"news-summary query=`{}` ({} .. {}): indexed_links={}, distinct_indexed_domains={}, unknown_domain_items={}, headline_clusters={}, summarized_links={}, coverage={:?}, query_ms={query_ms:.2}, db_bytes={db_bytes}",
		summary.query,
		from.to_rfc3339(),
		to.to_rfc3339(),
		summary.raw_item_count,
		summary.distinct_domain_count,
		summary.unknown_domain_items,
		summary.distinct_group_count,
		summary.summarized_item_count,
		summary.coverage.status,
	);
	println!("  {}", summary.epistemic_note);
	println!("  {}", summary.grouping_caveat);
	if let Some(note) = &summary.breakdown_note {
		println!("  {note}");
	}
	print_coverage(&summary.coverage);
	println!("  Indexed links by first-seen UTC date");
	for day in &summary.days {
		println!(
			"    {}: {} links, {} distinct indexed domains",
			day.date, day.item_count, day.distinct_domains
		);
	}
	println!("  Largest headline clusters");
	for group in summary
		.groups
		.iter()
		.filter(|group| group.item_count > 1)
		.take(top)
	{
		println!(
			"    [{} links, {} domains, {}] {}",
			group.item_count, group.distinct_domains, group.match_reason, group.canonical_title
		);
	}
	Ok(())
}

fn print_coverage(coverage: &WindowCoverage) {
	println!("  {}", coverage.note);
	for (source, status) in &coverage.by_source {
		println!("    {source}: {status:?}");
	}
	for entry in &coverage.entries {
		if entry.status == "complete" {
			if coverage.by_source.get(&entry.source_slug)
				== Some(&plumb_atlas::events::CoverageStatus::Partial)
				&& let (Some(from), Some(to)) = (entry.time_start, entry.time_end)
			{
				println!(
					"    {}: collected {} through {}",
					entry.source_slug,
					from.to_rfc3339(),
					to.to_rfc3339()
				);
			}
		} else if let Some(notes) = &entry.notes {
			println!("    {}: {notes}", entry.source_slug);
		}
	}
}

fn require_flag<'a>(flags: &'a BTreeMap<String, String>, name: &str) -> Result<&'a str, String> {
	flags
		.get(name)
		.map(String::as_str)
		.ok_or_else(|| format!("missing required option `--{name}`"))
}

fn parse_optional_f64(flags: &BTreeMap<String, String>, name: &str) -> Result<Option<f64>, String> {
	flags
		.get(name)
		.map(|v| {
			v.parse::<f64>()
				.map_err(|_| format!("invalid --{name} `{v}`"))
		})
		.transpose()
}

fn parse_optional_u32(flags: &BTreeMap<String, String>, name: &str) -> Result<Option<u32>, String> {
	flags
		.get(name)
		.map(|v| {
			v.parse::<u32>()
				.map_err(|_| format!("invalid --{name} `{v}`"))
		})
		.transpose()
}

fn parse_bool_flag(flags: &BTreeMap<String, String>, name: &str) -> bool {
	flags.get(name).is_some_and(|v| {
		matches!(
			v.trim().to_ascii_lowercase().as_str(),
			"1" | "true" | "yes" | "on"
		)
	})
}

fn parse_optional_area(
	flags: &BTreeMap<String, String>,
) -> Result<Option<UsgsRadiusFilter>, String> {
	let lat = parse_optional_f64(flags, "lat")?;
	let lon = parse_optional_f64(flags, "lon")?;
	let radius_km = parse_optional_f64(flags, "radius-km")?;

	match (lat, lon, radius_km) {
		(Some(la), Some(lo), Some(rk)) => {
			Ok(Some(UsgsRadiusFilter {
				lat: la,
				lon: lo,
				radius_km: rk,
			}))
		}
		(None, None, None) => Ok(None),
		_ => Err("spatial filter requires all three of --lat, --lon, and --radius-km".to_owned()),
	}
}

fn parse_optional_kinds(
	flags: &BTreeMap<String, String>,
) -> Result<Option<Vec<EventKind>>, String> {
	flags
		.get("kinds")
		.map(|raw| {
			raw.split(',')
				.filter(|s| !s.trim().is_empty())
				.map(EventKind::from_str)
				.collect::<Result<Vec<_>, _>>()
		})
		.transpose()
}

fn parse_timestamp_start(raw: &str) -> Result<DateTime<Utc>, String> {
	if raw.eq_ignore_ascii_case("now") || raw.eq_ignore_ascii_case("today") {
		return Ok(
			DateTime::from_timestamp_millis(Utc::now().timestamp_millis())
				.expect("current UTC time has a millisecond representation"),
		);
	}
	if let Ok(dt) = DateTime::parse_from_rfc3339(raw) {
		return Ok(dt.with_timezone(&Utc));
	}
	if let Ok(date) = NaiveDate::parse_from_str(raw, "%Y-%m-%d")
		&& let Some(ndt) = date.and_hms_opt(0, 0, 0)
	{
		return Ok(ndt.and_utc());
	}
	Err(format!(
		"invalid timestamp `{raw}`; expected RFC 3339, YYYY-MM-DD, or `now`"
	))
}

fn parse_timestamp_end(raw: &str) -> Result<DateTime<Utc>, String> {
	if raw.eq_ignore_ascii_case("now") || raw.eq_ignore_ascii_case("today") {
		return Ok(
			DateTime::from_timestamp_millis(Utc::now().timestamp_millis())
				.expect("current UTC time has a millisecond representation"),
		);
	}
	if let Ok(dt) = DateTime::parse_from_rfc3339(raw) {
		return Ok(dt.with_timezone(&Utc));
	}
	if let Ok(date) = NaiveDate::parse_from_str(raw, "%Y-%m-%d")
		&& let Some(ndt) = date.and_hms_milli_opt(23, 59, 59, 999)
	{
		return Ok(ndt.and_utc());
	}
	Err(format!(
		"invalid timestamp `{raw}`; expected RFC 3339, YYYY-MM-DD, or `now`"
	))
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn date_only_end_includes_the_entire_last_millisecond() {
		let end = parse_timestamp_end("2023-10-31").unwrap();
		assert_eq!(end.to_rfc3339(), "2023-10-31T23:59:59.999+00:00");
	}

	#[test]
	fn documented_event_example_matches_the_recorded_usgs_request() {
		use plumb_atlas::usgs::DEFAULT_USGS_URL;
		use plumb_atlas::usgs::USGS_MAX_PAGE_LIMIT;
		use plumb_atlas::usgs::build_usgs_query_url;

		let readme = include_str!("../../README.md");
		let args = readme
			.lines()
			.find_map(|line| line.strip_prefix("cargo xtask atlas collect-events "))
			.unwrap();
		let pairs: Vec<_> = args.split_whitespace().collect();
		let (pairs, remainder) = pairs.as_chunks::<2>();
		assert!(
			remainder.is_empty(),
			"each option in the example needs a value"
		);
		let flags = pairs
			.iter()
			.map(|&[name, value]| (name.trim_start_matches("--").to_owned(), value.to_owned()))
			.collect();
		let from = parse_timestamp_start(require_flag(&flags, "from").unwrap()).unwrap();
		let to = parse_timestamp_end(require_flag(&flags, "to").unwrap()).unwrap();
		let area = parse_optional_area(&flags).unwrap();
		let url = build_usgs_query_url(
			DEFAULT_USGS_URL,
			from,
			to,
			None,
			area,
			USGS_MAX_PAGE_LIMIT,
			1,
		)
		.unwrap();
		assert_eq!(
			url,
			concat!(
				"https://earthquake.usgs.gov/fdsnws/event/1/query?format=geojson&",
				"starttime=2023-10-05T00%3A00%3A00&endtime=2023-10-09T23%3A59%3A59&",
				"orderby=time&limit=20000&offset=1&latitude=31.400000&longitude=34.470000&maxradiuskm=300.000",
			)
		);
	}
}
