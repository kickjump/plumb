//! Client-safe shared types and deterministic helpers for world events, news
//! coverage, coverage honesty, and near-copy grouping.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::fmt;
use std::str::FromStr;

use chrono::DateTime;
use chrono::Duration;
use chrono::Utc;
use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;

use crate::types::BBox;
use crate::types::CoverageEntry;
use crate::types::SourceRecord;

/// Default maximum events returned per page.
pub const EVENT_QUERY_DEFAULT_LIMIT: u32 = 100;

/// Hard upper bound on events returned in a single page.
pub const EVENT_QUERY_MAX_LIMIT: u32 = 1_000;

/// Default maximum news items returned per page.
pub const NEWS_QUERY_DEFAULT_LIMIT: u32 = 100;

/// Hard upper bound on news items returned in a single page.
pub const NEWS_QUERY_MAX_LIMIT: u32 = 1_000;

/// Maximum allowed length (in Unicode scalar values) of a news search query.
pub const NEWS_QUERY_MAX_CHARS: usize = 120;

/// Maximum number of rows used for summary breakdowns and headline grouping.
pub const NEWS_SUMMARY_MAX_ROWS: u64 = 2_000;

const MAX_FUZZY_ANCHORS: usize = 64;

/// Maximum upstream HTTP response size (bytes) accepted for one news API page (4 MiB).
pub const NEWS_MAX_RESPONSE_BYTES: usize = 4 * 1024 * 1024;

/// Maximum excerpt length retained for any news item (never full article text).
pub const MAX_NEWS_EXCERPT_CHARS: usize = 400;

/// Standard epistemic notice attached to news queries and summaries.
pub const NEWS_EPISTEMIC_NOTE: &str = "Counts are unique links returned by the GDELT index for this query. Publication totals and times are unknown. First seen records when the index found a link. These records establish neither event occurrence nor independent reporting. Coverage gaps can omit matching links.";

/// Standard explanation of the heuristic near-copy grouping and its blind spots.
pub const NEWS_GROUPING_CAVEAT: &str = "Headline clusters are heuristic. Exact normalized titles are grouped within 48 hours. Fuzzy matching checks up to 64 candidate anchors with compatible words, numbers and outcomes. It can miss translated reprints and rewritten wire stories, and can merge distinct developments with similar headlines.";

/// Calendar and point meanings for combined event queries.
pub const EVENT_SOURCE_NOTE: &str = "USGS records earthquake origin times and epicentres. EONET records each dated observation and its representative hazard point. Wikipedia records UTC listing days and, when unambiguous, linked-article coordinates as place hints.";

/// Checks the inclusive time bounds used by atlas storage and queries.
///
/// # Errors
///
/// Returns an error for reversed bounds or precision finer than SQLite stores.
pub fn validate_context_window(from: DateTime<Utc>, to: DateTime<Utc>) -> Result<(), &'static str> {
	if to < from {
		return Err("window end must be at or after its start");
	}
	if [from, to]
		.iter()
		.any(|timestamp| !timestamp.timestamp_subsec_nanos().is_multiple_of(1_000_000))
	{
		return Err("atlas windows accept timestamps at millisecond precision");
	}
	Ok(())
}
/// Classification of a dated world event stored in `atlas_events`.
#[derive(
	Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
	/// Seismic event (earthquake or tremor).
	Earthquake,
	/// Cyclone, hurricane, typhoon, severe storm, or extreme wind event.
	Storm,
	/// Wildfire or large vegetation fire.
	Wildfire,
	/// Volcanic eruption, ash plume, or significant volcanic unrest.
	VolcanicActivity,
	/// Orbital or suborbital rocket or spacecraft launch.
	Launch,
	/// Military clash, strike, shelling, insurgency, or armed attack.
	ArmedConflict,
	/// Public demonstration, rally, strike, or civil unrest.
	Protest,
	/// Election, treaty, legislative action, coup, or diplomatic milestone.
	PoliticalEvent,
	/// Non-classified natural or industrial disaster (flood, landslide, crash, explosion).
	Disaster,
	/// Event that does not fit one of the specific kinds above.
	Other,
}

impl EventKind {
	/// Every supported event kind in canonical order.
	pub const ALL: [Self; 10] = [
		Self::Earthquake,
		Self::Storm,
		Self::Wildfire,
		Self::VolcanicActivity,
		Self::Launch,
		Self::ArmedConflict,
		Self::Protest,
		Self::PoliticalEvent,
		Self::Disaster,
		Self::Other,
	];

	/// Returns the canonical `snake_case` database representation.
	pub const fn as_str(self) -> &'static str {
		match self {
			Self::Earthquake => "earthquake",
			Self::Storm => "storm",
			Self::Wildfire => "wildfire",
			Self::VolcanicActivity => "volcanic_activity",
			Self::Launch => "launch",
			Self::ArmedConflict => "armed_conflict",
			Self::Protest => "protest",
			Self::PoliticalEvent => "political_event",
			Self::Disaster => "disaster",
			Self::Other => "other",
		}
	}
}

impl fmt::Display for EventKind {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.write_str(self.as_str())
	}
}

impl FromStr for EventKind {
	type Err = String;

	fn from_str(s: &str) -> Result<Self, Self::Err> {
		match s.trim().to_ascii_lowercase().as_str() {
			"earthquake" | "earthquakes" | "quake" => Ok(Self::Earthquake),
			"storm" | "storms" | "cyclone" | "hurricane" | "typhoon" => Ok(Self::Storm),
			"wildfire" | "wildfires" | "fire" => Ok(Self::Wildfire),
			"volcanic_activity" | "volcano" | "volcanoes" | "eruption" => {
				Ok(Self::VolcanicActivity)
			}
			"launch" | "launches" => Ok(Self::Launch),
			"armed_conflict" | "conflict" | "armed" | "war" => Ok(Self::ArmedConflict),
			"protest" | "protests" => Ok(Self::Protest),
			"political_event" | "political" | "politics" => Ok(Self::PoliticalEvent),
			"disaster" | "disasters" => Ok(Self::Disaster),
			"other" => Ok(Self::Other),
			other => Err(format!("unknown event kind `{other}`")),
		}
	}
}

/// How precisely an event's `occurred_at` timestamp is known by its source.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TimePrecision {
	/// Known to the second (for example USGS earthquake origin time).
	Second,
	/// Known to the minute.
	Minute,
	/// Known to the hour (for example 6-hourly storm track fixes).
	Hour,
	/// Known only to the calendar day (for example Wikipedia Current Events daily entries).
	Day,
	/// Known only to the calendar month.
	Month,
}

impl TimePrecision {
	/// Returns the canonical `snake_case` database representation.
	pub const fn as_str(self) -> &'static str {
		match self {
			Self::Second => "second",
			Self::Minute => "minute",
			Self::Hour => "hour",
			Self::Day => "day",
			Self::Month => "month",
		}
	}
}

impl fmt::Display for TimePrecision {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.write_str(self.as_str())
	}
}

impl FromStr for TimePrecision {
	type Err = String;

	fn from_str(s: &str) -> Result<Self, Self::Err> {
		match s.trim().to_ascii_lowercase().as_str() {
			"second" => Ok(Self::Second),
			"minute" => Ok(Self::Minute),
			"hour" => Ok(Self::Hour),
			"day" => Ok(Self::Day),
			"month" => Ok(Self::Month),
			other => Err(format!("unknown time precision `{other}`")),
		}
	}
}

/// Whether the queried time window has actually been collected into the atlas.
///
/// This distinguishes "nothing collected for this window" from "collected, and
/// nothing matched".
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CoverageStatus {
	/// No completed collection covers any part of the requested window.
	NotCollected,
	/// Only part of the requested window (or a partial/failed run) is recorded.
	Partial,
	/// Completed collection record(s) span the entire requested window.
	Collected,
}

/// Honest coverage report attached to event and news queries.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct WindowCoverage {
	/// Overall coverage state for the queried window.
	pub status: CoverageStatus,
	/// Plain-language explanation suitable for direct display in the UI.
	pub note: String,
	/// Matching coverage ledger records considered when computing `status`.
	pub entries: Vec<CoverageEntry>,
	/// Scope and date coverage for each catalogue considered.
	pub by_source: BTreeMap<String, CoverageStatus>,
}

/// Meaning of the timestamp at which an event record is indexed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EventTimeBasis {
	/// Reported earthquake origin time.
	OriginTime,
	/// Timestamp of a source observation.
	Observation,
	/// UTC date of the Wikipedia listing.
	PortalListing,
}

/// Meaning of the coordinate used to index an event.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EventPointBasis {
	/// Reported earthquake epicentre.
	Epicentre,
	/// Representative point for a hazard observation.
	HazardPoint,
	/// Coordinate of a linked article, useful as a location hint.
	LinkedArticle,
}

/// Licence and attribution for adapted Wikipedia listing text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct EventAttribution {
	/// Daily page with the contributing authors in its history.
	pub source_page: String,
	/// Human-readable attribution.
	pub credit: String,
	/// Licence under which the adapted listing is released.
	pub licence_url: String,
	/// Changes made when preparing the text.
	pub changes: String,
}

/// One dated, optionally located event stored in `atlas_events`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EventRecord {
	/// Source slug from `atlas_sources` (for example `usgs-earthquakes`).
	pub source_slug: String,
	/// The upstream source's own stable identifier for this event.
	pub source_event_id: String,
	/// Top-level event classification.
	pub kind: EventKind,
	/// Concise human-readable headline or title.
	pub title: String,
	/// Short plain-text summary.
	pub summary: String,
	/// Origin, observation or listing timestamp (UTC), as specified by `time_basis`.
	pub indexed_at: DateTime<Utc>,
	/// What the indexed timestamp represents.
	pub time_basis: EventTimeBasis,
	/// Precision of `indexed_at`.
	pub time_precision: TimePrecision,
	/// What the indexed point represents, when a point is available.
	pub point_basis: Option<EventPointBasis>,
	/// WGS 84 latitude, interpreted according to `point_basis`.
	pub lat: Option<f64>,
	/// WGS 84 longitude, interpreted according to `point_basis`.
	pub lon: Option<f64>,
	/// Human-readable place label (for example `48 km SE of Madang, Papua New Guinea`).
	pub place_label: Option<String>,
	/// Country name or ISO code when known.
	pub country: Option<String>,
	/// Link to the source record or reference article.
	pub url: Option<String>,
	/// Attribution for text adapted from Wikipedia.
	pub attribution: Option<EventAttribution>,
	/// Numeric magnitude when applicable (for example earthquake magnitude or wind speed).
	pub magnitude: Option<f64>,
	/// Unit for `magnitude` (for example `mag` or `kts`).
	pub magnitude_unit: Option<String>,
	/// Timestamp when the atlas fetched this event.
	pub fetched_at: DateTime<Utc>,
}

/// An event returned by a spatial distance search, paired with its geodesic distance.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NearbyEvent {
	/// The event record.
	pub event: EventRecord,
	/// WGS 84 geodesic distance from the search point in kilometres.
	pub distance_km: f64,
}

/// Position after the last event in a distance-ordered page.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EventCursor {
	/// Exact geodesic distance used for ordering.
	pub distance_m: f64,
	/// Indexed time used to break distance ties.
	pub indexed_at: DateTime<Utc>,
	/// Stable tie-breaker for events at the same distance and time.
	pub event_key: String,
	/// Collection revision of the page that issued this cursor.
	pub revision: u64,
}

/// Position after the last indexed link in a news page.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NewsCursor {
	/// First-seen time in the index.
	pub first_seen_at: DateTime<Utc>,
	/// Stable tie-breaker for links indexed together.
	pub item_key: String,
	/// Collection revision of the page that issued this cursor.
	pub revision: u64,
}

/// Bounded, paginated response for nearby event queries.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EventsPage {
	/// Events on this page, ordered nearest first and most recent first on ties.
	pub items: Vec<NearbyEvent>,
	/// Page size applied.
	pub limit: u32,
	/// Whether more matching events exist after this page.
	pub has_more: bool,
	/// Continue a page at this sort position.
	pub next: Option<EventCursor>,
	/// Distinct sources represented on this page, with licence attribution.
	pub sources: Vec<SourceRecord>,
	/// Honest coverage status for the queried window and location.
	pub coverage: WindowCoverage,
	/// What the source timestamps and points represent.
	pub source_note: String,
}

/// Event counts for one UTC calendar day, broken down by kind.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct EventDayCount {
	/// UTC calendar date (`YYYY-MM-DD`).
	pub date: String,
	/// Total matching events on this day.
	pub total: u64,
	/// Counts keyed by canonical [`EventKind`] string.
	pub by_kind: BTreeMap<String, u64>,
}

/// Timeline summary of event counts per day by kind across a time window.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EventTimeline {
	/// Inclusive start of the queried window.
	pub from: DateTime<Utc>,
	/// Inclusive end of the queried window.
	pub to: DateTime<Utc>,
	/// Daily counts ordered chronologically.
	pub days: Vec<EventDayCount>,
	/// Total matching events across the window.
	pub total_events: u64,
	/// Aggregate counts keyed by [`EventKind`] string.
	pub counts_by_kind: BTreeMap<String, u64>,
	/// Aggregate counts keyed by `source_slug`.
	pub counts_by_source: BTreeMap<String, u64>,
	/// Distinct sources represented in these counts, for licence attribution.
	pub sources: Vec<SourceRecord>,
	/// Honest coverage status for the queried window.
	pub coverage: WindowCoverage,
	/// What the source timestamps and points represent.
	pub source_note: String,
}

/// One stored news article reference (link, metadata, and at most a short excerpt;
/// never full article text).
///
/// A news item's existence is evidence that a publisher printed a claim, not
/// that the reported event occurred.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NewsItemRecord {
	/// Source slug from `atlas_sources` (for example `gdelt-doc-2`).
	pub source_slug: String,
	/// Normalized query key under which this item was collected.
	pub query_key: String,
	/// Article URL.
	pub url: String,
	/// Article headline/title.
	pub title: String,
	/// Normalized title used by the near-copy grouping heuristic.
	pub normalized_title: String,
	/// Short excerpt when provided by the source (at most 400 characters; never full text).
	pub excerpt: Option<String>,
	/// Publisher domain or outlet identifier.
	pub publisher: String,
	/// Publisher's country when reported by the source.
	pub publisher_country: Option<String>,
	/// Article language when reported by the source.
	pub language: Option<String>,
	/// Publication timestamp when explicitly supplied by the source.
	pub published_at: Option<DateTime<Utc>>,
	/// First-seen timestamp recorded by the upstream news index.
	pub first_seen_at: DateTime<Utc>,
	/// Places mentioned in the article when supplied by the source.
	pub mentioned_places: Vec<String>,
	/// Timestamp when the atlas fetched this item.
	pub fetched_at: DateTime<Utc>,
}

/// Bounded, paginated response for news items matching a query and time window.
///
/// A news item's existence is evidence that something was published, not that
/// it happened.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NewsPage {
	/// Normalized query key.
	pub query: String,
	/// Inclusive start of the queried window.
	pub from: DateTime<Utc>,
	/// Inclusive end of the queried window.
	pub to: DateTime<Utc>,
	/// News items on this page, ordered most recent first.
	pub items: Vec<NewsItemRecord>,
	/// Page size applied.
	pub limit: u32,
	/// Whether more items exist past this page.
	pub has_more: bool,
	/// Continue a page at this sort position.
	pub next: Option<NewsCursor>,
	/// Distinct sources represented in this page, for licence attribution.
	pub sources: Vec<SourceRecord>,
	/// Honest coverage status for this query and window.
	pub coverage: WindowCoverage,
	/// Epistemic notice clarifying that publication is not proof of occurrence.
	pub epistemic_note: String,
}

/// News volume for one UTC calendar day.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NewsDayCount {
	/// UTC calendar date (`YYYY-MM-DD`).
	pub date: String,
	/// Raw article count on this day.
	pub item_count: u64,
	/// Distinct indexed domains on this day.
	pub distinct_domains: u64,
}

/// A heuristic cluster of near-identical news items (such as wire reprints).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NewsGroup {
	/// Representative headline (the earliest seen item in the group).
	pub canonical_title: String,
	/// Normalized headline key for this group.
	pub normalized_title: String,
	/// Total raw articles grouped together.
	pub item_count: u64,
	/// Distinct indexed domains in this headline cluster.
	pub distinct_domains: u64,
	/// Sorted indexed domain names in this group.
	pub domains: Vec<String>,
	/// Earliest timestamp in the group.
	pub first_seen_at: DateTime<Utc>,
	/// Latest timestamp in the group.
	pub last_seen_at: DateTime<Utc>,
	/// Up to five sample article URLs from the group.
	pub sample_urls: Vec<String>,
	/// How items were grouped (`singleton`, `exact_normalized_title`, or `near_title_and_time`).
	pub match_reason: String,
}

/// Coverage and independence summary for news items about a query across a time window.
///
/// A news item's existence is evidence that something was published, not that
/// it happened. The near-copy grouping is a heuristic and reports its caveats.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NewsSummary {
	/// Normalized query key.
	pub query: String,
	/// Inclusive start of the queried window.
	pub from: DateTime<Utc>,
	/// Inclusive end of the queried window.
	pub to: DateTime<Utc>,
	/// Total stored articles matching the query and window.
	pub raw_item_count: u64,
	/// Number of distinct indexed domains in the summarized subset.
	pub distinct_domain_count: u64,
	/// Number of items without a usable domain in the summarized subset.
	pub unknown_domain_items: u64,
	/// Number of stored links used for the domain, day and cluster breakdowns.
	pub summarized_item_count: u64,
	/// Last first-seen timestamp in the summarized subset when the breakdowns are capped.
	pub summarized_through: Option<DateTime<Utc>>,
	/// Explains which UTC days the capped breakdowns include and which counts are missing.
	pub breakdown_note: Option<String>,
	/// Heuristic count of distinct near-copy story groups.
	pub distinct_group_count: u64,
	/// Always `true`, marking `distinct_group_count` and `groups` as heuristic.
	pub grouping_is_heuristic: bool,
	/// Plain-language explanation of the heuristic and what it can miss.
	pub grouping_caveat: String,
	/// Whether the candidate limit excluded possible fuzzy matches from this summary.
	pub fuzzy_search_capped: bool,
	/// Epistemic notice clarifying that publication is not proof of occurrence.
	pub epistemic_note: String,
	/// First-seen UTC day counts and distinct indexed domains within the summarized subset.
	pub days: Vec<NewsDayCount>,
	/// Near-copy groups sorted by `item_count` descending (bounded to top 200 groups).
	pub groups: Vec<NewsGroup>,
	/// Distinct sources behind the stored items, for licence attribution.
	pub sources: Vec<SourceRecord>,
	/// Honest coverage status for this query and window.
	pub coverage: WindowCoverage,
}

/// Parameters for upserting one news item into `atlas_news_items`.
///
/// Never stores full article text; any excerpt is truncated to at most
/// [`MAX_NEWS_EXCERPT_CHARS`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct UpsertNewsItemParams {
	/// Article URL.
	pub url: String,
	/// Headline/title.
	pub title: String,
	/// Short excerpt (truncated to at most 400 chars).
	pub excerpt: Option<String>,
	/// Publisher domain or outlet name.
	pub publisher: String,
	/// Publisher country when known.
	pub publisher_country: Option<String>,
	/// Article language when known.
	pub language: Option<String>,
	/// Publication timestamp when explicitly supplied by the source.
	pub published_at: Option<DateTime<Utc>>,
	/// First-seen timestamp from the upstream index.
	pub first_seen_at: DateTime<Utc>,
	/// Places mentioned in the article when supplied by the source.
	pub mentioned_places: Vec<String>,
	/// Fetch timestamp.
	pub fetched_at: DateTime<Utc>,
}

/// Summary returned after collecting events for a time window.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct EventCollectSummary {
	/// Total events written or updated across all requested sources.
	pub events_written: u64,
	/// Events written per `source_slug`.
	pub by_source: BTreeMap<String, u64>,
	/// Number of steps executed.
	pub steps_executed: usize,
	/// Requested sources that did not publish a window, with reasons.
	pub source_errors: BTreeMap<String, String>,
}

/// Summary returned after collecting news items for a query and time window.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NewsCollectSummary {
	/// Normalized query key.
	pub query_key: String,
	/// Total news items written or updated.
	pub items_written: u64,
	/// Number of time-slice fetches executed.
	pub slices_executed: usize,
	/// True when the query/window was already covered and skipped upstream fetches.
	pub already_covered: bool,
}

/// Global WGS 84 bounding box used for worldwide coverage ledger entries.
pub const fn world_bbox() -> BBox {
	BBox {
		west: -180.0,
		south: -90.0,
		east: 180.0,
		north: 90.0,
	}
}

/// Normalizes a user search query into a canonical storage and coverage key.
///
/// Collapses whitespace and lowercases Unicode characters so `"  Starship  "`
/// and `"starship"` resolve to the same stored coverage key.
pub fn normalize_query_key(query: &str) -> String {
	query
		.split_whitespace()
		.collect::<Vec<_>>()
		.join(" ")
		.to_lowercase()
}

/// Truncates a string cleanly on a UTF-8 character boundary to at most `max_chars`.
pub fn truncate_chars(text: &str, max_chars: usize) -> String {
	let trimmed = text.trim();
	let mut chars = trimmed.chars();
	let taken: String = chars.by_ref().take(max_chars).collect();

	if chars.next().is_some() {
		let prefix: String = taken.chars().take(max_chars.saturating_sub(1)).collect();
		format!("{}…", prefix.trim_end())
	} else {
		taken
	}
}

/// Normalizes a publisher host/name (lowercase, strips leading `www.` and `m.`).
pub fn normalize_publisher(raw: &str) -> String {
	let lower = raw.trim().to_ascii_lowercase();
	let stripped = lower
		.strip_prefix("www.")
		.or_else(|| lower.strip_prefix("m."))
		.or_else(|| lower.strip_prefix("amp."))
		.unwrap_or(&lower);
	stripped.to_owned()
}

/// Normalizes a news headline for near-copy comparison without publisher hints.
pub fn normalize_news_title(title: &str) -> String {
	normalize_news_title_for_publisher(title, None)
}

/// Normalizes a news headline for near-copy comparison, optionally stripping a
/// trailing publisher/wire attribution suffix such as `" - Reuters"` or `" | CNN"`.
pub fn normalize_news_title_for_publisher(title: &str, publisher: Option<&str>) -> String {
	let mut working = title.trim().to_owned();

	// Strip trailing ` | Outlet` or ` - Outlet` branding suffix when it looks like a
	// short outlet/wire tag (or matches the article's publisher domain).
	working = strip_trailing_outlet_suffix(&working, publisher);

	// Normalize Unicode dashes/quotes/apostrophes to ASCII equivalents before cleaning.
	let ascii_punct: String = working
		.chars()
		.map(|c| {
			match c {
				'\u{2018}' | '\u{2019}' | '\u{02BC}' | '`' => '\'',
				'\u{201C}' | '\u{201D}' => '"',
				'\u{2013}' | '\u{2014}' => '-',
				other => other,
			}
		})
		.collect();

	let mut lower = ascii_punct.to_lowercase();

	// Strip common leading wire prefixes repeatedly (e.g. "UPDATE 2-EXCLUSIVE: ...").
	loop {
		let next = strip_leading_wire_prefix(&lower);
		if next.len() == lower.len() {
			break;
		}
		lower = next.to_owned();
	}

	// Remove possessive `'s` so "SpaceX's Starship" and "SpaceX Starship" align.
	let no_possessive = lower.replace("'s ", " ");
	let no_possessive = no_possessive.strip_suffix("'s").unwrap_or(&no_possessive);

	// Keep alphanumeric tokens separated by single spaces.
	let mut out = String::with_capacity(no_possessive.len());
	let mut prev_space = true;

	for ch in no_possessive.chars() {
		if ch.is_alphanumeric() {
			out.push(ch);
			prev_space = false;
		} else if !prev_space {
			out.push(' ');
			prev_space = true;
		}
	}

	out.trim().to_owned()
}

fn strip_leading_wire_prefix(text: &str) -> &str {
	let trimmed = text.trim_start();

	for prefix in [
		"breaking:",
		"breaking news:",
		"exclusive:",
		"exclusive-",
		"watch:",
		"watch live:",
		"video:",
		"live:",
		"live updates:",
		"analysis:",
		"opinion:",
		"refile-",
		"refile:",
		"corrected-",
		"corrected:",
		"rpt-",
		"rpt:",
		"factbox-",
		"factbox:",
		"explainer-",
		"explainer:",
		"wrapup-",
	] {
		if let Some(rest) = trimmed.strip_prefix(prefix) {
			return rest.trim_start();
		}
	}

	// Match `update 1-`, `update 2:`, `wrapup 1-`, etc.
	for stem in ["update ", "wrapup ", "refile "] {
		if let Some(after_stem) = trimmed.strip_prefix(stem) {
			let digits_len = after_stem.bytes().take_while(u8::is_ascii_digit).count();
			if digits_len > 0 {
				let after_digits = after_stem[digits_len..].trim_start();
				if let Some(rest) = after_digits
					.strip_prefix('-')
					.or_else(|| after_digits.strip_prefix(':'))
				{
					return rest.trim_start();
				}
			}
		}
	}

	trimmed
}

fn strip_trailing_outlet_suffix(title: &str, publisher: Option<&str>) -> String {
	let pub_stem = publisher.and_then(|p| {
		let norm = normalize_publisher(p);
		norm.split('.').next().map(str::to_owned)
	});

	for sep in [" | ", " - ", " — ", " – "] {
		if let Some((head, tail)) = title.rsplit_once(sep) {
			let head_words = head.split_whitespace().count();
			let tail_trimmed = tail.trim();
			let tail_words = tail_trimmed.split_whitespace().count();

			let max_tail_words = if sep == " | " { 10 } else { 4 };
			if head_words < 4 || tail_words == 0 || tail_words > max_tail_words {
				continue;
			}

			let tail_lower = tail_trimmed.to_lowercase();
			let tail_compact: String = tail_lower.chars().filter(|c| c.is_alphanumeric()).collect();

			let matches_pub = pub_stem
				.as_deref()
				.is_some_and(|stem| stem.len() >= 3 && tail_compact.contains(stem));
			let is_known_outlet = matches!(
				tail_lower.as_str(),
				"reuters"
					| "ap"
					| "ap news"
					| "associated press"
					| "afp"
					| "bbc"
					| "bbc news"
					| "cnn"
					| "bloomberg"
					| "yahoo"
					| "yahoo news"
					| "yahoo finance"
					| "msn"
					| "aol"
					| "the guardian"
					| "new york times"
					| "the new york times"
					| "washington post"
					| "the washington post"
					| "al jazeera"
					| "abc news"
					| "nbc news"
					| "cbs news"
					| "fox news"
					| "sky news"
					| "npr"
					| "pbs"
					| "cnbc"
					| "forbes"
					| "space.com"
			);

			if sep == " | " || matches_pub || is_known_outlet {
				return head.trim().to_owned();
			}
		}
	}

	title.to_owned()
}

const STOPWORDS: &[&str] = &[
	"a", "an", "and", "are", "as", "at", "be", "by", "for", "from", "has", "have", "in", "into",
	"is", "it", "its", "of", "on", "or", "s", "that", "the", "their", "this", "to", "was", "were",
	"will", "with",
];

const POSITIVE_OUTCOME_WORDS: &[&str] = &[
	"succeeds",
	"succeeded",
	"success",
	"successful",
	"successfully",
	"lands",
	"landed",
	"caught",
	"catches",
	"approved",
	"approves",
	"cleared",
	"confirmed",
	"confirms",
	"wins",
	"won",
	"survives",
	"survived",
];

const NEGATIVE_OUTCOME_WORDS: &[&str] = &[
	"fails",
	"failed",
	"failure",
	"explodes",
	"exploded",
	"explosion",
	"crashes",
	"crashed",
	"crash",
	"aborted",
	"aborts",
	"scrubbed",
	"scrubs",
	"cancelled",
	"canceled",
	"rejected",
	"rejects",
	"denied",
	"denies",
	"delayed",
	"delays",
	"lost",
	"loses",
	"destroyed",
	"not",
	"never",
];

fn significant_tokens(normalized: &str) -> BTreeSet<&str> {
	normalized
		.split_whitespace()
		.filter(|tok| tok.len() >= 2 && !STOPWORDS.contains(tok))
		.collect()
}

fn numeric_tokens(normalized: &str) -> BTreeSet<&str> {
	normalized
		.split_whitespace()
		.filter(|tok| tok.chars().any(|c| c.is_ascii_digit()))
		.collect()
}

fn outcome_polarity(tokens: &BTreeSet<&str>) -> (bool, bool) {
	let pos = tokens.iter().any(|t| POSITIVE_OUTCOME_WORDS.contains(t));
	let neg = tokens.iter().any(|t| NEGATIVE_OUTCOME_WORDS.contains(t));
	(pos, neg)
}

fn matchable_news_title(item: &NewsItemRecord) -> Option<Cow<'_, str>> {
	if item.title.ends_with('…') {
		return None;
	}
	let title = if item.normalized_title.is_empty() {
		Cow::Owned(normalize_news_title_for_publisher(
			&item.title,
			Some(&item.publisher),
		))
	} else {
		Cow::Borrowed(item.normalized_title.as_str())
	};
	title.chars().any(char::is_alphabetic).then_some(title)
}

/// Returns whether two news items share a normalized title or a fuzzy match
/// within 48 hours. Fuzzy matches require four significant tokens on each
/// side, at least 78% Jaccard overlap, matching numbers and compatible outcomes.
pub fn are_near_copies(a: &NewsItemRecord, b: &NewsItemRecord) -> Option<&'static str> {
	if (a.first_seen_at - b.first_seen_at).abs() > Duration::hours(48) {
		return None;
	}
	let norm_a = matchable_news_title(a)?;
	let norm_b = matchable_news_title(b)?;
	if norm_a == norm_b {
		return Some("exact_normalized_title");
	}

	let toks_a = significant_tokens(&norm_a);
	let toks_b = significant_tokens(&norm_b);

	if toks_a.len() < 4 || toks_b.len() < 4 {
		return None;
	}

	// Never merge headlines with different numbers (e.g. "Flight 14" vs "Flight 15").
	let nums_a = numeric_tokens(&norm_a);
	let nums_b = numeric_tokens(&norm_b);

	if nums_a != nums_b {
		return None;
	}

	// Never merge headlines with conflicting outcome polarity ("succeeds" vs "fails").
	let (pos_a, neg_a) = outcome_polarity(&toks_a);
	let (pos_b, neg_b) = outcome_polarity(&toks_b);

	if neg_a != neg_b || ((neg_a || neg_b) && pos_a != pos_b) {
		return None;
	}

	let intersection = toks_a.intersection(&toks_b).count();
	let union = toks_a.union(&toks_b).count();

	if union == 0 {
		return None;
	}

	let jaccard = intersection as f64 / union as f64;

	if jaccard >= 0.78 {
		Some("near_title_and_time")
	} else {
		None
	}
}

struct MutableGroup<'a> {
	anchor: &'a NewsItemRecord,
	match_title: Option<&'a str>,
	items: Vec<&'a NewsItemRecord>,
	had_fuzzy_match: bool,
}

/// Groups near-identical news items against each cluster's deterministic anchor
/// representative (avoiding transitive chaining drift).
pub fn cluster_near_copies(items: &[NewsItemRecord]) -> Vec<NewsGroup> {
	cluster_headlines(items).0
}

fn cluster_headlines(items: &[NewsItemRecord]) -> (Vec<NewsGroup>, bool) {
	let mut ordered: Vec<&NewsItemRecord> = items.iter().collect();
	ordered.sort_by(|a, b| {
		a.first_seen_at
			.cmp(&b.first_seen_at)
			.then_with(|| a.url.cmp(&b.url))
			.then_with(|| a.title.cmp(&b.title))
			.then_with(|| a.normalized_title.cmp(&b.normalized_title))
			.then_with(|| a.publisher.cmp(&b.publisher))
	});

	let titles: Vec<_> = ordered.iter().copied().map(matchable_news_title).collect();
	let exact = exact_headline_groups(&ordered, &titles);
	let (groups, fuzzy_search_capped) = merge_fuzzy_headline_groups(exact);

	let mut result: Vec<NewsGroup> = groups.iter().map(finalize_news_group).collect();

	result.sort_by(|a, b| {
		b.item_count
			.cmp(&a.item_count)
			.then_with(|| b.distinct_domains.cmp(&a.distinct_domains))
			.then_with(|| a.canonical_title.cmp(&b.canonical_title))
	});

	(result, fuzzy_search_capped)
}

fn exact_headline_groups<'a>(
	items: &[&'a NewsItemRecord],
	titles: &'a [Option<Cow<'a, str>>],
) -> Vec<MutableGroup<'a>> {
	let mut groups: Vec<MutableGroup<'_>> = Vec::new();
	let mut latest_by_title = BTreeMap::<&str, usize>::new();

	for (&item, title) in items.iter().zip(titles) {
		let title = title.as_deref();
		if let Some(title) = title {
			if let Some(&index) = latest_by_title.get(title)
				&& item.first_seen_at - groups[index].anchor.first_seen_at <= Duration::hours(48)
			{
				groups[index].items.push(item);
				continue;
			}
			latest_by_title.insert(title, groups.len());
		}
		groups.push(MutableGroup {
			anchor: item,
			match_title: title,
			items: vec![item],
			had_fuzzy_match: false,
		});
	}
	groups
}

fn merge_fuzzy_headline_groups(exact: Vec<MutableGroup<'_>>) -> (Vec<MutableGroup<'_>>, bool) {
	type TokenPostings<'a> = BTreeMap<&'a str, Vec<usize>>;
	let mut index = BTreeMap::<(BTreeSet<&str>, Option<bool>), TokenPostings<'_>>::new();
	let mut groups: Vec<MutableGroup<'_>> = Vec::new();
	let mut capped = false;

	for group in exact {
		let Some(title) = group.match_title else {
			groups.push(group);
			continue;
		};
		let tokens = significant_tokens(title);
		if tokens.len() < 4 {
			groups.push(group);
			continue;
		}

		// At 78% Jaccard overlap the first shared token must be in both sorted
		// prefixes. Use those prefixes to keep unrelated headlines out of the scan.
		let prefix_len = tokens.len() - (tokens.len() * 78).div_ceil(100) + 1;
		let (positive, negative) = outcome_polarity(&tokens);
		let prefix = tokens.iter().copied().take(prefix_len);
		let postings = index
			.entry((numeric_tokens(title), negative.then_some(positive)))
			.or_default();
		let latest = group.items.last().unwrap_or(&group.anchor).first_seen_at;
		let mut candidates = BTreeSet::new();

		for token in prefix.clone() {
			if let Some(anchors) = postings.get(token) {
				candidates.extend(
					anchors
						.iter()
						.rev()
						.take_while(|&&candidate| {
							latest - groups[candidate].anchor.first_seen_at <= Duration::hours(48)
						})
						.take(MAX_FUZZY_ANCHORS + 1)
						.copied(),
				);
			}
		}
		capped |= candidates.len() > MAX_FUZZY_ANCHORS;
		let matched = candidates
			.into_iter()
			.rev()
			.take(MAX_FUZZY_ANCHORS)
			.find(|&index| are_near_copies(groups[index].anchor, group.anchor).is_some());

		if let Some(index) = matched {
			groups[index].items.extend(group.items);
			groups[index].had_fuzzy_match = true;
		} else {
			for token in prefix {
				postings.entry(token).or_default().push(groups.len());
			}
			groups.push(group);
		}
	}
	(groups, capped)
}

fn finalize_news_group(g: &MutableGroup<'_>) -> NewsGroup {
	let mut domains = BTreeSet::new();
	let mut sample_urls = Vec::new();
	let mut first_seen = g.anchor.first_seen_at;
	let mut last_seen = first_seen;

	for item in &g.items {
		if item.publisher != "unknown" {
			domains.insert(item.publisher.clone());
		}
		let ts = item.first_seen_at;
		if ts < first_seen {
			first_seen = ts;
		}
		if ts > last_seen {
			last_seen = ts;
		}
		if sample_urls.len() < 5 && !sample_urls.contains(&item.url) {
			sample_urls.push(item.url.clone());
		}
	}

	let match_reason = if g.items.len() == 1 {
		"singleton"
	} else if g.had_fuzzy_match {
		"near_title_and_time"
	} else {
		"exact_normalized_title"
	};

	let normalized_title = if g.anchor.normalized_title.is_empty() {
		normalize_news_title_for_publisher(&g.anchor.title, Some(&g.anchor.publisher))
	} else {
		g.anchor.normalized_title.clone()
	};

	NewsGroup {
		canonical_title: g.anchor.title.clone(),
		normalized_title,
		item_count: g.items.len() as u64,
		distinct_domains: domains.len() as u64,
		domains: domains.into_iter().collect(),
		first_seen_at: first_seen,
		last_seen_at: last_seen,
		sample_urls,
		match_reason: match_reason.to_owned(),
	}
}

/// Computes a full [`NewsSummary`] from a slice of stored [`NewsItemRecord`]s.
pub fn summarize_news_items(
	query: &str,
	from: DateTime<Utc>,
	to: DateTime<Utc>,
	items: &[NewsItemRecord],
	raw_item_count: u64,
	sources: Vec<SourceRecord>,
	coverage: WindowCoverage,
) -> NewsSummary {
	let mut all_domains = BTreeSet::new();
	let mut unknown_domain_items = 0;
	let mut per_day: BTreeMap<String, (u64, BTreeSet<String>)> = BTreeMap::new();

	for item in items {
		let day = item.first_seen_at.format("%Y-%m-%d").to_string();
		let entry = per_day.entry(day).or_default();
		entry.0 += 1;
		if item.publisher == "unknown" {
			unknown_domain_items += 1;
		} else {
			all_domains.insert(item.publisher.clone());
			entry.1.insert(item.publisher.clone());
		}
	}

	let days = per_day
		.into_iter()
		.map(|(date, (item_count, pubs))| {
			NewsDayCount {
				date,
				item_count,
				distinct_domains: pubs.len() as u64,
			}
		})
		.collect();

	let (mut groups, fuzzy_search_capped) = cluster_headlines(items);
	let distinct_group_count = groups.len() as u64;
	groups.truncate(200);
	let summarized_item_count = items.len() as u64;
	let summarized_through = if summarized_item_count < raw_item_count {
		items.iter().map(|item| item.first_seen_at).max()
	} else {
		None
	};
	let breakdown_note = summarized_through.map(|cutoff| {
		let first_day = from.date_naive();
		let cutoff_day = cutoff.date_naive();
		format!("Breakdowns are capped at the first {summarized_item_count} of {raw_item_count} stored links. The UTC days covered run from {first_day} through {cutoff_day}. Counts on {cutoff_day} may be incomplete, and counts for later days in the window are missing.")
	});
	let mut grouping_caveat = NEWS_GROUPING_CAVEAT.to_owned();
	if fuzzy_search_capped {
		grouping_caveat.push_str(" The candidate limit was reached in this summary. Skipped fuzzy matches may leave reprints in separate clusters.");
	}

	NewsSummary {
		query: normalize_query_key(query),
		from,
		to,
		raw_item_count: raw_item_count.max(items.len() as u64),
		distinct_domain_count: all_domains.len() as u64,
		unknown_domain_items,
		summarized_item_count,
		summarized_through,
		breakdown_note,
		distinct_group_count,
		grouping_is_heuristic: true,
		grouping_caveat,
		fuzzy_search_capped,
		epistemic_note: NEWS_EPISTEMIC_NOTE.to_owned(),
		days,
		groups,
		sources,
		coverage,
	}
}

/// Evaluates whether `entries` (already filtered to the relevant area/layer)
/// fully cover the requested `[from, to]` window.
pub fn evaluate_window_coverage(
	from: DateTime<Utc>,
	to: DateTime<Utc>,
	entries: Vec<CoverageEntry>,
) -> WindowCoverage {
	let mut complete_spans: Vec<(DateTime<Utc>, DateTime<Utc>)> = Vec::new();
	let mut has_partial_overlap = false;

	for entry in &entries {
		let (Some(start), Some(end)) = (entry.time_start, entry.time_end) else {
			continue;
		};

		if end < from || start > to {
			continue;
		}

		if entry.status == "complete" {
			complete_spans.push((start, end));
		} else {
			has_partial_overlap = true;
		}
	}

	if complete_spans.is_empty() && !has_partial_overlap {
		return WindowCoverage {
			status: CoverageStatus::NotCollected,
			note: format!(
				"Nothing has been collected for {} to {} yet; zero results does not mean nothing happened.",
				from.format("%Y-%m-%d"),
				to.format("%Y-%m-%d"),
			),
			entries,
			by_source: BTreeMap::new(),
		};
	}

	complete_spans.sort_by_key(|&(start, _)| start);
	let mut merged: Vec<(DateTime<Utc>, DateTime<Utc>)> = Vec::new();

	for (start, end) in complete_spans {
		if let Some(last) = merged.last_mut() {
			// Inclusive SQLite timestamps have millisecond resolution.
			if start
				<= last
					.1
					.checked_add_signed(Duration::milliseconds(1))
					.unwrap_or(last.1)
			{
				if end > last.1 {
					last.1 = end;
				}
				continue;
			}
		}
		merged.push((start, end));
	}

	let fully_covered = merged.iter().any(|&(s, e)| s <= from && e >= to);

	if fully_covered {
		WindowCoverage {
			status: CoverageStatus::Collected,
			note: "The requested catalogue window was collected.".to_owned(),
			entries,
			by_source: BTreeMap::new(),
		}
	} else {
		WindowCoverage {
			status: CoverageStatus::Partial,
			note: format!(
				"Only part of {} to {} has completed collection records; uncollected gaps remain.",
				from.format("%Y-%m-%d"),
				to.format("%Y-%m-%d"),
			),
			entries,
			by_source: BTreeMap::new(),
		}
	}
}
