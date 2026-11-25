//! GDELT Project DOC 2.0 API news search adapter (`mode=ArtList`).
//!
//! Keyless open news index maintained by the GDELT Project.
//!
//! # Usage policy & limits (verified live)
//!
//! - GDELT DOC 2.0 enforces at most **one request every 5 seconds** (HTTP 429
//!   otherwise); [`crate::http_client::PoliteHttpClient::with_defaults`]
//!   paces requests to `api.gdeltproject.org` at 6.2 seconds.
//! - Each `ArtList` response returns at most **250 articles** (`maxrecords=250`).
//!   We slice multi-day windows by UTC day (and split any saturated day once
//!   into 12-hour halves) so larger windows are not silently truncated at 250.
//! - GDELT DOC 2.0 covers a rolling ~3-month search window; older queries return
//!   empty sets.
//! - We store only article URL, title, publisher domain, country, language, and
//!   timestamps — never full article text.

use chrono::DateTime;
use chrono::Duration;
use chrono::NaiveDateTime;
use chrono::Utc;
use serde::Deserialize;

use crate::events::normalize_news_title_for_publisher;
use crate::events::normalize_publisher;
use crate::events::truncate_chars;
use crate::types::SourceRecord;

/// Source slug registered in `atlas_sources` for the GDELT DOC 2.0 API.
pub const SOURCE_GDELT_DOC: &str = "gdelt-doc-2";

/// Default GDELT DOC 2.0 API endpoint.
pub const DEFAULT_GDELT_URL: &str = "https://api.gdeltproject.org/api/v2/doc/doc";

/// Maximum records returned per GDELT DOC 2.0 `ArtList` request.
pub const GDELT_MAX_RECORDS: u32 = 250;

/// Built-in catalogue entry for the GDELT DOC 2.0 API.
pub fn gdelt_source_record() -> SourceRecord {
	SourceRecord {
		slug: SOURCE_GDELT_DOC.to_owned(),
		name: "GDELT Project DOC 2.0 API".to_owned(),
		publisher: "The GDELT Project".to_owned(),
		licence: "GDELT Open Data (Attribution Requested)".to_owned(),
		attribution_text: "News discovery metadata from the GDELT Project DOC 2.0 API (gdeltproject.org).".to_owned(),
		terms_summary: "Free and open for commercial and non-commercial use with attribution to the GDELT Project. Enforces <=1 request per 5 seconds, 250 records per request, and a rolling ~3-month retention window. Only article links and metadata are stored (never full text).".to_owned(),
		url: "https://www.gdeltproject.org/about.html#termsofuse".to_owned(),
		kind: "news".to_owned(),
	}
}

/// One UTC time slice to fetch from GDELT DOC 2.0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GdeltSlice {
	/// Inclusive slice start (UTC).
	pub start: DateTime<Utc>,
	/// Inclusive slice end (UTC).
	pub end: DateTime<Utc>,
}

impl GdeltSlice {
	/// Deterministic checkpoint name for background jobs.
	pub fn step_name(self, idx: usize) -> String {
		format!(
			"gdelt_slice_{idx}_{}_{}",
			self.start.format("%Y%m%d%H%M%S"),
			self.end.format("%Y%m%d%H%M%S"),
		)
	}
}

/// Normalized news item parsed from a GDELT DOC 2.0 `ArtList` article entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedGdeltArticle {
	/// Article URL.
	pub url: String,
	/// Article headline/title.
	pub title: String,
	/// Normalized title for near-copy grouping.
	pub normalized_title: String,
	/// Publisher domain (lowercased, `www.` stripped).
	pub publisher: String,
	/// Publisher's source country when reported by GDELT.
	pub publisher_country: Option<String>,
	/// Article language when reported by GDELT.
	pub language: Option<String>,
	/// First-seen timestamp (`seendate`) recorded by GDELT.
	pub first_seen_at: DateTime<Utc>,
	/// Places mentioned (GDELT DOC `ArtList` does not return per-article places, so empty).
	pub mentioned_places: Vec<String>,
}

/// Plans per-UTC-day slices covering `[from, to]` so multi-day windows are
/// fetched cleanly without hitting GDELT's 250-record single-response cap on
/// multi-day spans.
pub fn plan_gdelt_day_slices(from: DateTime<Utc>, to: DateTime<Utc>) -> Vec<GdeltSlice> {
	if to < from {
		return Vec::new();
	}

	let mut slices = Vec::new();
	let mut cursor = from;

	while cursor <= to {
		let day_end = cursor
			.date_naive()
			.and_hms_opt(23, 59, 59)
			.map_or(to, |dt| dt.and_utc())
			.min(to);

		slices.push(GdeltSlice {
			start: cursor,
			end: day_end,
		});

		if day_end >= to {
			break;
		}

		cursor = day_end + Duration::seconds(1);
	}

	slices
}

/// Splits a saturated slice (250 records returned) into two halves if the slice
/// is longer than 2 hours, so high-volume days retain better recall without
/// exploding request counts.
pub fn split_slice_in_half(slice: GdeltSlice) -> Option<(GdeltSlice, GdeltSlice)> {
	let span = slice.end - slice.start;
	if span <= Duration::hours(2) {
		return None;
	}
	let mid = slice.start + Duration::seconds(span.num_seconds() / 2);
	let right_start = mid + Duration::seconds(1);
	if right_start > slice.end {
		return None;
	}
	Some((
		GdeltSlice {
			start: slice.start,
			end: mid,
		},
		GdeltSlice {
			start: right_start,
			end: slice.end,
		},
	))
}

/// Builds a GDELT DOC 2.0 `ArtList` query URL carrying ONLY the searched subject
/// and date bounds.
///
/// # Errors
///
/// Returns an error if `query` is empty or `base_url` is not a valid URL.
pub fn build_gdelt_artlist_url(
	base_url: &str,
	query: &str,
	start: DateTime<Utc>,
	end: DateTime<Utc>,
	max_records: u32,
) -> Result<String, String> {
	let trimmed = query.trim();
	if trimmed.is_empty() {
		return Err("news query must not be empty".to_owned());
	}

	let gdelt_query = if trimmed.contains(char::is_whitespace)
		&& !(trimmed.starts_with('"') && trimmed.ends_with('"'))
	{
		format!("\"{trimmed}\"")
	} else {
		trimmed.to_owned()
	};

	let params = [
		("query", gdelt_query),
		("mode", "ArtList".to_owned()),
		(
			"maxrecords",
			max_records.clamp(1, GDELT_MAX_RECORDS).to_string(),
		),
		("format", "json".to_owned()),
		("startdatetime", start.format("%Y%m%d%H%M%S").to_string()),
		("enddatetime", end.format("%Y%m%d%H%M%S").to_string()),
	];

	let url = reqwest::Url::parse_with_params(base_url, &params)
		.map_err(|e| format!("invalid GDELT URL `{base_url}`: {e}"))?;
	Ok(url.into())
}

#[derive(Debug, Deserialize)]
struct GdeltArtListResponse {
	#[serde(default)]
	articles: Vec<GdeltArticleRaw>,
}

#[derive(Debug, Deserialize)]
struct GdeltArticleRaw {
	url: Option<String>,
	title: Option<String>,
	seendate: Option<String>,
	domain: Option<String>,
	language: Option<String>,
	sourcecountry: Option<String>,
}

/// Parses a GDELT DOC 2.0 `ArtList` JSON response.
///
/// # Errors
///
/// Returns an error if a non-empty response is neither valid JSON nor an empty
/// GDELT result.
pub fn parse_gdelt_artlist_json(body: &[u8]) -> Result<Vec<ParsedGdeltArticle>, String> {
	let text = std::str::from_utf8(body)
		.map_err(|e| format!("GDELT response was not valid UTF-8: {e}"))?
		.trim();

	if text.is_empty() || text == "{}" {
		return Ok(Vec::new());
	}

	let parsed: GdeltArtListResponse = serde_json::from_str(text).map_err(|e| {
		let snippet: String = text.chars().take(160).collect();
		format!("failed to parse GDELT ArtList JSON ({e}): {snippet}")
	})?;

	let mut out = Vec::with_capacity(parsed.articles.len());

	for raw in parsed.articles {
		let Some(url) = raw
			.url
			.as_deref()
			.map(str::trim)
			.filter(|u| !u.is_empty())
			.map(|u| truncate_chars(u, 1200))
		else {
			continue;
		};

		let Some(title) = raw
			.title
			.as_deref()
			.map(str::trim)
			.filter(|t| !t.is_empty())
			.map(|t| truncate_chars(t, 600))
		else {
			continue;
		};

		let Some(first_seen_at) = raw.seendate.as_deref().and_then(parse_gdelt_seendate) else {
			continue;
		};

		let publisher = raw
			.domain
			.as_deref()
			.map(normalize_publisher)
			.filter(|d| !d.is_empty())
			.or_else(|| {
				reqwest::Url::parse(&url)
					.ok()
					.and_then(|u| u.host_str().map(normalize_publisher))
			})
			.unwrap_or_else(|| "unknown".to_owned());

		let normalized_title = normalize_news_title_for_publisher(&title, Some(&publisher));

		let publisher_country = raw
			.sourcecountry
			.as_deref()
			.map(str::trim)
			.filter(|s| !s.is_empty())
			.map(|s| truncate_chars(s, 120));

		let language = raw
			.language
			.as_deref()
			.map(str::trim)
			.filter(|s| !s.is_empty())
			.map(|s| truncate_chars(s, 80));

		out.push(ParsedGdeltArticle {
			url,
			title,
			normalized_title: truncate_chars(&normalized_title, 600),
			publisher: truncate_chars(&publisher, 200),
			publisher_country,
			language,
			first_seen_at,
			mentioned_places: Vec::new(),
		});
	}

	Ok(out)
}

/// Parses GDELT's compact UTC timestamp format `YYYYMMDDTHHMMSSZ` (or RFC 3339 fallback).
pub fn parse_gdelt_seendate(raw: &str) -> Option<DateTime<Utc>> {
	let trimmed = raw.trim();
	if let Ok(ndt) = NaiveDateTime::parse_from_str(trimmed, "%Y%m%dT%H%M%SZ") {
		return Some(ndt.and_utc());
	}
	DateTime::parse_from_rfc3339(trimmed)
		.ok()
		.map(|dt| dt.with_timezone(&Utc))
}
