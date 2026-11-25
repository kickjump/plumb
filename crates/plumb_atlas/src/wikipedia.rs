//! Wikipedia Current Events portal adapter (`Portal:Current events/YYYY Month D`).
//!
//! Fetches daily portal wikitext via the English Wikipedia `MediaWiki` Action API,
//! parses structured event bullets with their section headings and links, and
//! resolves WGS 84 coordinates for linked place pages via `MediaWiki` `GeoData`
//! (`prop=coordinates`).
//!
//! Wikipedia text is licensed under **CC BY-SA 4.0** (Share-Alike). We store
//! only dates, concise titles, short summaries, coordinates, and links, clearly
//! tagged with `source_slug = "wikipedia-current-events"` so share-alike
//! content remains attributed and separable from other sources.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::HashMap;

use chrono::DateTime;
use chrono::Datelike;
use chrono::NaiveDate;
use chrono::Utc;
use leptoskit_db::geo::Geography;
use leptoskit_db::geo::Point;
use serde::Deserialize;
use sha2::Digest;
use sha2::Sha256;

use crate::events::EventKind;
use crate::events::TimePrecision;
use crate::events::truncate_chars;
use crate::types::SourceRecord;

/// Source slug registered in `atlas_sources` for Wikipedia Current Events.
pub const SOURCE_WIKIPEDIA_CURRENT_EVENTS: &str = "wikipedia-current-events";

/// Default English Wikipedia `MediaWiki` Action API endpoint.
pub const DEFAULT_WIKIPEDIA_API_URL: &str = "https://en.wikipedia.org/w/api.php";

/// Maximum titles requested per `MediaWiki` Action API batch call (anonymous cap is 50).
pub const WIKIPEDIA_BATCH_SIZE: usize = 50;

/// Built-in catalogue entry for Wikipedia's Current Events portal.
pub fn wikipedia_source_record() -> SourceRecord {
	SourceRecord {
		slug: SOURCE_WIKIPEDIA_CURRENT_EVENTS.to_owned(),
		name: "Wikipedia Portal: Current Events".to_owned(),
		publisher: "Wikipedia contributors / Wikimedia Foundation".to_owned(),
		licence: "CC-BY-SA-4.0".to_owned(),
		attribution_text: "Curated daily event summaries from Wikipedia contributors (Portal:Current events), licensed under CC BY-SA 4.0.".to_owned(),
		terms_summary: "Adapted listing text is available under Creative Commons Attribution-ShareAlike 4.0 International. Credit the contributors via the daily portal page and retain the licence and modification notice.".to_owned(),
		url: "https://en.wikipedia.org/wiki/Portal:Current_events".to_owned(),
		kind: "events".to_owned(),
	}
}

/// Resolved `GeoData` coordinate for a Wikipedia article title.
#[derive(Clone, Debug, PartialEq)]
pub struct WikiPlaceCoord {
	/// Canonical Wikipedia page title.
	pub title: String,
	/// WGS 84 latitude.
	pub lat: f64,
	/// WGS 84 longitude.
	pub lon: f64,
	/// Optional ISO 3166-1 alpha-2 country code from `GeoData`.
	pub country: Option<String>,
	/// Optional `GeoData` feature type (`city`, `country`, `adm1st`, `landmark`, etc.).
	pub place_type: Option<String>,
}

/// Intermediate parsed event bullet before or after coordinate attachment.
#[derive(Clone, Debug, PartialEq)]
pub struct ParsedWikipediaEvent {
	/// Deterministic source event ID (`<YYYY-MM-DD>:<hash16>`).
	pub source_event_id: String,
	/// Mapped Plumb [`EventKind`].
	pub kind: EventKind,
	/// Concise plain-text event title (max 240 chars).
	pub title: String,
	/// Short plain-text summary (max 500 chars).
	pub summary: String,
	/// UTC midnight of the portal day.
	pub occurred_at: DateTime<Utc>,
	/// Precision (always [`TimePrecision::Day`] for Current Events portal pages).
	pub time_precision: TimePrecision,
	/// Best matched WGS 84 point resolved from linked Wikipedia place pages.
	pub location: Option<Geography<Point>>,
	/// Place title chosen for `location`.
	pub place_label: Option<String>,
	/// Country code or name resolved from linked place/country pages.
	pub country: Option<String>,
	/// First cited external URL or the Wikipedia portal day page URL.
	pub url: Option<String>,
	/// Wikipedia article titles linked directly in this bullet (in order of appearance).
	pub bullet_links: Vec<String>,
	/// Wikipedia article titles linked in ancestor context bullets.
	pub context_links: Vec<String>,
}

/// Returns the Wikipedia portal page title for a calendar date
/// (for example `Portal:Current_events/2023_October_7`).
pub fn portal_page_title(date: NaiveDate) -> String {
	let month = match date.month() {
		1 => "January",
		2 => "February",
		3 => "March",
		4 => "April",
		5 => "May",
		6 => "June",
		7 => "July",
		8 => "August",
		9 => "September",
		10 => "October",
		11 => "November",
		_ => "December",
	};
	format!(
		"Portal:Current_events/{}_{}_{}",
		date.year(),
		month,
		date.day()
	)
}

/// Returns the public Wikipedia URL for a portal day page.
pub fn portal_page_url(date: NaiveDate) -> String {
	format!("https://en.wikipedia.org/wiki/{}", portal_page_title(date))
}

/// Lists all inclusive UTC calendar dates between `from` and `to`.
pub fn dates_in_window(from: DateTime<Utc>, to: DateTime<Utc>) -> Vec<NaiveDate> {
	let mut current = from.date_naive();
	let end = to.date_naive();
	let mut days = Vec::new();

	while current <= end {
		days.push(current);
		let Some(next) = current.succ_opt() else {
			break;
		};
		current = next;
	}

	days
}

/// Builds a `MediaWiki` Action API URL to fetch wikitext for a batch of portal pages.
///
/// # Errors
///
/// Returns an error if `api_url` is not a valid URL.
pub fn build_wikitext_batch_url(api_url: &str, page_titles: &[String]) -> Result<String, String> {
	let titles = page_titles.join("|");
	let params = [
		("action", "query"),
		("titles", &titles),
		("prop", "revisions"),
		("rvprop", "content"),
		("rvslots", "main"),
		("redirects", "1"),
		("format", "json"),
		("formatversion", "2"),
	];
	let url = reqwest::Url::parse_with_params(api_url, params)
		.map_err(|e| format!("invalid Wikipedia API URL `{api_url}`: {e}"))?;
	Ok(url.into())
}

/// Builds a `MediaWiki` Action API URL to resolve `GeoData` coordinates for a batch of article titles.
///
/// # Errors
///
/// Returns an error if `api_url` is not a valid URL.
pub fn build_coordinates_batch_url(api_url: &str, titles: &[String]) -> Result<String, String> {
	let joined = titles.join("|");
	let params = [
		("action", "query"),
		("titles", &joined),
		("prop", "coordinates"),
		("coprop", "country|type"),
		("colimit", "max"),
		("redirects", "1"),
		("format", "json"),
		("formatversion", "2"),
	];
	let url = reqwest::Url::parse_with_params(api_url, params)
		.map_err(|e| format!("invalid Wikipedia API URL `{api_url}`: {e}"))?;
	Ok(url.into())
}

#[derive(Debug, Deserialize)]
struct WikiQueryResponse {
	query: Option<WikiQueryPayload>,
	error: Option<serde_json::Value>,
	#[serde(rename = "continue")]
	continuation: Option<serde_json::Value>,
}

impl WikiQueryResponse {
	fn complete_payload(self) -> Result<WikiQueryPayload, String> {
		if let Some(error) = self.error {
			return Err(format!("MediaWiki returned an API error: {error}"));
		}
		if self.continuation.is_some() {
			return Err(
				"MediaWiki response is capped and needs continuation; collect a smaller batch"
					.to_owned(),
			);
		}
		self.query
			.ok_or_else(|| "MediaWiki response omitted its query payload".to_owned())
	}
}

#[derive(Debug, Deserialize)]
struct WikiQueryPayload {
	#[serde(default)]
	normalized: Vec<WikiTitleMap>,
	#[serde(default)]
	redirects: Vec<WikiTitleMap>,
	pages: Vec<WikiPage>,
}

#[derive(Debug, Deserialize)]
struct WikiTitleMap {
	from: String,
	to: String,
}

#[derive(Debug, Deserialize)]
struct WikiPage {
	title: Option<String>,
	#[serde(default)]
	missing: bool,
	#[serde(default)]
	revisions: Vec<WikiRevision>,
	#[serde(default)]
	coordinates: Vec<WikiCoord>,
}

#[derive(Debug, Deserialize)]
struct WikiRevision {
	slots: Option<WikiSlots>,
}

#[derive(Debug, Deserialize)]
struct WikiSlots {
	main: Option<WikiMainSlot>,
}

#[derive(Debug, Deserialize)]
struct WikiMainSlot {
	content: Option<String>,
}

#[derive(Debug, Deserialize)]
struct WikiCoord {
	lat: f64,
	lon: f64,
	#[serde(default)]
	primary: bool,
	globe: Option<String>,
	country: Option<String>,
	#[serde(rename = "type")]
	place_type: Option<String>,
}

/// Extracts `(date, wikitext)` pairs from a `MediaWiki` `prop=revisions` batch response.
///
/// # Errors
///
/// Returns an error if the JSON payload is invalid.
pub fn parse_wikitext_batch_response(
	body: &[u8],
	requested_dates: &[NaiveDate],
) -> Result<Vec<(NaiveDate, String)>, String> {
	let resp: WikiQueryResponse = serde_json::from_slice(body)
		.map_err(|e| format!("failed to parse Wikipedia revisions response: {e}"))?;
	let query = resp.complete_payload()?;

	let mut by_title: HashMap<String, String> = HashMap::new();
	for page in query.pages {
		if page.missing {
			continue;
		}
		let Some(title) = page.title else {
			continue;
		};
		let content = page
			.revisions
			.into_iter()
			.next()
			.and_then(|r| r.slots)
			.and_then(|s| s.main)
			.and_then(|m| m.content);
		if let Some(wikitext) = content {
			by_title.insert(canonical_wiki_key(&title), wikitext);
		}
	}

	let mut out = Vec::new();
	for &date in requested_dates {
		let title = portal_page_title(date);
		if let Some(wikitext) = by_title.get(&canonical_wiki_key(&title)) {
			out.push((date, wikitext.clone()));
		}
	}

	Ok(out)
}

/// Parses a `MediaWiki` `prop=coordinates` batch response into a map from normalized
/// title key (including redirected/unnormalized aliases) to [`WikiPlaceCoord`].
///
/// # Errors
///
/// Returns an error if the JSON payload is invalid.
pub fn parse_coordinates_batch_response(
	body: &[u8],
) -> Result<HashMap<String, WikiPlaceCoord>, String> {
	let resp: WikiQueryResponse = serde_json::from_slice(body)
		.map_err(|e| format!("failed to parse Wikipedia coordinates response: {e}"))?;
	let query = resp.complete_payload()?;

	let mut coords_by_canonical: HashMap<String, WikiPlaceCoord> = HashMap::new();

	for page in query.pages {
		if page.missing {
			continue;
		}
		let Some(title) = page.title else {
			continue;
		};
		let chosen = page
			.coordinates
			.iter()
			.find(|c| c.primary && is_earth_coord(c))
			.or_else(|| page.coordinates.iter().find(|c| is_earth_coord(c)));
		let Some(coord) = chosen else {
			continue;
		};

		coords_by_canonical.insert(
			canonical_wiki_key(&title),
			WikiPlaceCoord {
				title,
				lat: coord.lat,
				lon: coord.lon,
				country: coord.country.clone().filter(|s| !s.trim().is_empty()),
				place_type: coord.place_type.clone().filter(|s| !s.trim().is_empty()),
			},
		);
	}

	let mut alias_to_target: HashMap<String, String> = HashMap::new();
	for entry in query.redirects {
		alias_to_target.insert(
			canonical_wiki_key(&entry.from),
			canonical_wiki_key(&entry.to),
		);
	}
	for entry in query.normalized {
		let from_key = canonical_wiki_key(&entry.from);
		let to_key = canonical_wiki_key(&entry.to);
		let resolved = alias_to_target.get(&to_key).cloned().unwrap_or(to_key);
		alias_to_target.insert(from_key, resolved);
	}

	let mut resolved = coords_by_canonical.clone();
	for (alias, target) in alias_to_target {
		if let Some(coord) = coords_by_canonical.get(&target) {
			resolved.insert(alias, coord.clone());
		}
	}

	Ok(resolved)
}

fn is_earth_coord(c: &WikiCoord) -> bool {
	let earth = c
		.globe
		.as_deref()
		.is_none_or(|g| g.eq_ignore_ascii_case("earth"));
	earth
		&& c.lat.is_finite()
		&& c.lon.is_finite()
		&& (-90.0..=90.0).contains(&c.lat)
		&& (-180.0..=180.0).contains(&c.lon)
}

/// Normalizes a Wikipedia page title for hash-map lookups.
pub fn canonical_wiki_key(title: &str) -> String {
	let trimmed = title.split('#').next().unwrap_or(title).trim();
	let spaced = trimmed.replace('_', " ");
	let mut chars = spaced.chars();
	match chars.next() {
		Some(first) => {
			let mut out = first.to_uppercase().to_string();
			out.push_str(chars.as_str());
			out
		}
		None => String::new(),
	}
}

/// Parses one Wikipedia Current Events daily portal page's wikitext into
/// structured events (before coordinate enrichment).
pub fn parse_portal_day_wikitext(date: NaiveDate, wikitext: &str) -> Vec<ParsedWikipediaEvent> {
	let Some(occurred_at) = date.and_hms_opt(0, 0, 0).map(|dt| dt.and_utc()) else {
		return Vec::new();
	};
	let fallback_url = portal_page_url(date);
	let date_prefix = date.format("%Y-%m-%d").to_string();
	let raw_bullets = collect_portal_bullets(wikitext);

	let mut events = Vec::with_capacity(raw_bullets.len());
	let mut seen_ids = BTreeSet::new();

	for (section, ancestors, raw_body) in raw_bullets {
		if let Some(ev) = build_wikipedia_event(
			&date_prefix,
			occurred_at,
			&fallback_url,
			&section,
			&ancestors,
			&raw_body,
		) && seen_ids.insert(ev.source_event_id.clone())
		{
			events.push(ev);
		}
	}

	events
}

/// Checks that the current-events template and its listing format are recognizable.
pub fn recognized_portal_day(wikitext: &str, events: &[ParsedWikipediaEvent]) -> bool {
	let lines = portal_lines(wikitext);
	lines
		.first()
		.is_some_and(|line| line.starts_with("{{Current events"))
		&& lines.last().is_some_and(|line| line == "}}")
		&& lines.iter().skip(1).all(|line| {
			line == "}}"
				|| extract_section_heading(line).is_some()
				|| matches!(line.as_str(), "|content=" | "|content =")
				|| (!events.is_empty() && line.starts_with('*'))
		})
}

fn portal_lines(wikitext: &str) -> Vec<String> {
	let mut lines = Vec::<String>::new();
	let mut in_comment = false;
	for raw in wikitext.lines() {
		let mut line = raw.trim();
		while in_comment || line.starts_with("<!--") {
			if let Some((_, after)) = line.split_once("-->") {
				in_comment = false;
				line = after.trim();
			} else {
				in_comment = true;
				line = "";
				break;
			}
		}
		if line.is_empty() {
			continue;
		}
		if raw.starts_with(char::is_whitespace)
			&& !line.starts_with(['*', '{', '}', '|', '#', '<'])
			&& extract_section_heading(line).is_none()
			&& let Some(previous) = lines
				.last_mut()
				.filter(|previous| previous.starts_with('*'))
		{
			previous.push(' ');
			previous.push_str(line);
		} else {
			lines.push(line.to_owned());
		}
	}
	lines
}

type RawPortalBullet = (String, Vec<(String, Vec<String>)>, String);

fn collect_portal_bullets(wikitext: &str) -> Vec<RawPortalBullet> {
	let mut current_section = String::new();
	let mut stack: Vec<(usize, String, Vec<String>)> = Vec::new();
	let mut raw_bullets = Vec::new();
	let lines = portal_lines(wikitext);

	for (idx, line) in lines.iter().enumerate() {
		let trimmed = line.trim();
		if trimmed.is_empty()
			|| trimmed.starts_with("<!--")
			|| trimmed.starts_with("{{Current events")
			|| trimmed == "}}"
			|| trimmed.starts_with('|')
		{
			continue;
		}

		if let Some(heading) = extract_section_heading(trimmed) {
			current_section = heading;
			stack.clear();
			continue;
		}

		let depth = trimmed.bytes().take_while(|&b| b == b'*').count();
		if depth == 0 {
			continue;
		}

		let body = trimmed[depth..].trim();
		if body.is_empty() {
			continue;
		}

		while stack.last().is_some_and(|(d, ..)| *d >= depth) {
			stack.pop();
		}

		let next_depth = lines
			.iter()
			.skip(idx + 1)
			.map(|l| l.trim())
			.find(|l| {
				!l.is_empty()
					&& !l.starts_with("<!--")
					&& (l.starts_with('*') || extract_section_heading(l).is_some())
			})
			.map_or(0, |l| l.bytes().take_while(|&b| b == b'*').count());

		let plain_short = strip_wikitext(body);
		let links = extract_wiki_links(body);
		let has_ext_link = extract_first_external_url(body).is_some();
		let is_topic_container =
			next_depth > depth && (!has_ext_link || plain_short.split_whitespace().count() <= 10);

		if !is_topic_container {
			let ancestors: Vec<(String, Vec<String>)> = stack
				.iter()
				.map(|(_, label, lks)| (label.clone(), lks.clone()))
				.collect();
			raw_bullets.push((current_section.clone(), ancestors, body.to_owned()));
		}

		stack.push((depth, plain_short, links));
	}

	raw_bullets
}

fn build_wikipedia_event(
	date_prefix: &str,
	occurred_at: DateTime<Utc>,
	fallback_url: &str,
	section: &str,
	ancestors: &[(String, Vec<String>)],
	raw_body: &str,
) -> Option<ParsedWikipediaEvent> {
	let plain = strip_wikitext(raw_body);
	if plain.len() < 12 {
		return None;
	}

	let bullet_links = extract_wiki_links(raw_body);
	let mut context_links = Vec::new();
	for (_, ancestor_links) in ancestors {
		for link in ancestor_links {
			if !context_links.contains(link) && !bullet_links.contains(link) {
				context_links.push(link.clone());
			}
		}
	}

	let topic_prefix = ancestors
		.last()
		.map(|(label, _)| label.as_str())
		.filter(|label| !label.is_empty() && label.len() <= 80);

	let headline = first_sentence(&plain);
	let raw_title = match topic_prefix {
		Some(topic)
			if !headline
				.to_ascii_lowercase()
				.starts_with(&topic.to_ascii_lowercase()) =>
		{
			format!("{topic}: {headline}")
		}
		_ => headline.to_owned(),
	};

	let url = extract_first_external_url(raw_body).unwrap_or_else(|| fallback_url.to_owned());

	let mut hasher = Sha256::new();
	hasher.update(date_prefix.as_bytes());
	hasher.update(b"|");
	hasher.update(section.as_bytes());
	hasher.update(b"|");
	hasher.update(plain.as_bytes());
	let hash = hex::encode(hasher.finalize());

	Some(ParsedWikipediaEvent {
		source_event_id: format!("{date_prefix}:{}", &hash[..16]),
		kind: classify_wikipedia_event(section, topic_prefix.unwrap_or(""), &plain),
		title: truncate_chars(&raw_title, 240),
		summary: truncate_chars(&plain, 500),
		occurred_at,
		time_precision: TimePrecision::Day,
		location: None,
		place_label: None,
		country: None,
		url: Some(truncate_chars(&url, 1000)),
		bullet_links,
		context_links,
	})
}

/// Collects the deduplicated Wikipedia link titles worth geocoding for a slice of parsed events.
pub fn collect_candidate_place_titles(events: &[ParsedWikipediaEvent]) -> Vec<String> {
	let mut seen = BTreeSet::new();
	for ev in events {
		for link in ev.bullet_links.iter().chain(ev.context_links.iter()) {
			let key = canonical_wiki_key(link);
			if is_plausible_place_link(&key) {
				seen.insert(key);
			}
		}
	}
	seen.into_iter().collect()
}

/// Attaches the most specific resolved WGS 84 coordinate and country to each event.
pub fn attach_coordinates<S: std::hash::BuildHasher>(
	events: &mut [ParsedWikipediaEvent],
	coords: &HashMap<String, WikiPlaceCoord, S>,
) {
	for ev in events {
		let mut candidates = ev
			.bullet_links
			.iter()
			.filter_map(|link| coords.get(&canonical_wiki_key(link)));
		if let Some(place) = candidates.next()
			&& candidates.all(|other| other.title == place.title)
		{
			ev.location = Some(Geography(Point::new(place.lon, place.lat)));
			ev.place_label = Some(truncate_chars(&place.title, 300));
			ev.country = place
				.country
				.as_deref()
				.map(|value| truncate_chars(value, 120));
		}
	}
}

fn is_plausible_place_link(title: &str) -> bool {
	if title.is_empty() || title.len() > 100 {
		return false;
	}
	if title.contains(':') {
		return false;
	}
	true
}

fn extract_section_heading(trimmed: &str) -> Option<String> {
	if trimmed.starts_with("==") && trimmed.ends_with("==") {
		let heading = strip_wikitext(trimmed.trim_matches('=').trim());
		if !heading.is_empty() && heading.len() <= 80 {
			return Some(heading);
		}
	}
	if let Some(inner) = trimmed
		.strip_prefix("'''")
		.and_then(|s| s.strip_suffix("'''"))
	{
		let clean = strip_wikitext(inner);
		if !clean.is_empty() && clean.len() <= 80 {
			return Some(clean);
		}
	}
	if let Some(inner) = trimmed.strip_prefix(';') {
		let clean = strip_wikitext(inner);
		if !clean.is_empty() && clean.len() <= 80 {
			return Some(clean);
		}
	}
	None
}

fn extract_wiki_links(wikitext: &str) -> Vec<String> {
	let mut links = Vec::new();
	let mut rest = wikitext;

	while let Some(start) = rest.find("[[") {
		rest = &rest[start + 2..];
		let Some(end) = rest.find("]]") else {
			break;
		};
		let inner = &rest[..end];
		rest = &rest[end + 2..];

		let target = inner.split('|').next().unwrap_or(inner).trim();
		let target = target.split('#').next().unwrap_or(target).trim();
		if !target.is_empty() && !target.contains(':') {
			let canonical = canonical_wiki_key(target);
			if !links.contains(&canonical) {
				links.push(canonical);
			}
		}
	}

	links
}

fn extract_first_external_url(wikitext: &str) -> Option<String> {
	let mut rest = wikitext;
	while let Some(start) = rest.find('[') {
		if rest[start..].starts_with("[[") {
			rest = &rest[start + 2..];
			continue;
		}
		rest = &rest[start + 1..];
		let Some(end) = rest.find(']') else {
			break;
		};
		let inner = rest[..end].trim();
		rest = &rest[end + 1..];

		if inner.starts_with("https://") || inner.starts_with("http://") {
			let url = inner.split_whitespace().next().unwrap_or("");
			if !url.is_empty() {
				return Some(url.to_owned());
			}
		}
	}
	None
}

fn strip_wikitext(input: &str) -> String {
	let mut s = input.to_owned();
	while let Some(start) = s.find("<!--") {
		if let Some(end_rel) = s[start + 4..].find("-->") {
			s.replace_range(start..start + 4 + end_rel + 3, "");
		} else {
			break;
		}
	}

	let mut without_ext = String::with_capacity(s.len());
	let bytes = s.as_bytes();
	let mut i = 0;

	while i < bytes.len() {
		if bytes[i] == b'[' && bytes.get(i + 1) != Some(&b'[') {
			let tail = &s[i + 1..];
			if (tail.starts_with("http://") || tail.starts_with("https://"))
				&& let Some(end_rel) = tail.find(']')
			{
				i = i + 1 + end_rel + 1;
				continue;
			}
		}
		if let Some(ch) = s[i..].chars().next() {
			without_ext.push(ch);
			i += ch.len_utf8();
		} else {
			break;
		}
	}

	let mut unwrapped = String::with_capacity(without_ext.len());
	let mut rest = without_ext.as_str();
	while let Some(start) = rest.find("[[") {
		unwrapped.push_str(&rest[..start]);
		rest = &rest[start + 2..];
		if let Some(end) = rest.find("]]") {
			let inner = &rest[..end];
			let display = inner.rsplit('|').next().unwrap_or(inner);
			unwrapped.push_str(display);
			rest = &rest[end + 2..];
		} else {
			unwrapped.push_str("[[");
			break;
		}
	}
	unwrapped.push_str(rest);

	let mut no_tpl = String::with_capacity(unwrapped.len());
	let mut rest = unwrapped.as_str();
	while let Some(start) = rest.find("{{") {
		no_tpl.push_str(&rest[..start]);
		rest = &rest[start + 2..];
		if let Some(end) = rest.find("}}") {
			let inner = &rest[..end];
			if let Some(display) = simple_template_text(inner) {
				no_tpl.push_str(&display);
			}
			rest = &rest[end + 2..];
		} else {
			break;
		}
	}
	no_tpl.push_str(rest);

	let cleaned = no_tpl
		.replace("'''", "")
		.replace("''", "")
		.replace("&nbsp;", " ")
		.replace("&ndash;", "–")
		.replace("&mdash;", "—");

	cleaned.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn simple_template_text(inner: &str) -> Option<String> {
	let parts: Vec<&str> = inner.split('|').collect();
	let name = parts.first()?.trim().to_ascii_lowercase();
	match name.as_str() {
		"nowrap" | "lang" => parts.last().map(|s| s.trim().to_owned()),
		"convert" if parts.len() >= 3 => Some(format!("{} {}", parts[1].trim(), parts[2].trim())),
		_ => None,
	}
}

fn first_sentence(text: &str) -> &str {
	if let Some(pos) = text.find(". ")
		&& pos >= 20
	{
		return &text[..=pos];
	}
	text
}

fn classify_wikipedia_event(section: &str, topic: &str, text: &str) -> EventKind {
	let sec = section.to_ascii_lowercase();
	let combined = format!(
		"{} {}",
		topic.to_ascii_lowercase(),
		text.to_ascii_lowercase()
	);

	if combined.contains("earthquake") || combined.contains("tremor") {
		return EventKind::Earthquake;
	}
	if combined.contains("volcano")
		|| combined.contains("volcanic")
		|| combined.contains("eruption")
	{
		return EventKind::VolcanicActivity;
	}
	if combined.contains("wildfire")
		|| combined.contains("bushfire")
		|| combined.contains("forest fire")
	{
		return EventKind::Wildfire;
	}
	if combined.contains("hurricane")
		|| combined.contains("typhoon")
		|| combined.contains("cyclone")
		|| combined.contains("tropical storm")
		|| combined.contains("tornado")
	{
		return EventKind::Storm;
	}
	if combined.contains("protest")
		|| combined.contains("demonstration")
		|| combined.contains("demonstrators")
		|| combined.contains("general strike")
	{
		return EventKind::Protest;
	}

	if sec.contains("armed conflict") || sec.contains("attacks") {
		return EventKind::ArmedConflict;
	}

	let is_spaceflight_launch = (combined.contains("spacecraft")
		|| combined.contains("starship")
		|| combined.contains("falcon")
		|| combined.contains("orbital")
		|| combined.contains("satellite")
		|| combined.contains("spaceport")
		|| sec.contains("science"))
		&& (combined.contains("launch")
			|| combined.contains("lifts off")
			|| combined.contains("rocket"));
	if is_spaceflight_launch {
		return EventKind::Launch;
	}
	if sec.contains("disaster") || sec.contains("accident") {
		return EventKind::Disaster;
	}
	if sec.contains("politics")
		|| sec.contains("election")
		|| sec.contains("international relations")
	{
		return EventKind::PoliticalEvent;
	}

	if combined.contains("airstrike")
		|| combined.contains("missile")
		|| combined.contains("militant")
		|| combined.contains("invasion")
		|| combined.contains("shelling")
		|| combined.contains("ceasefire")
	{
		return EventKind::ArmedConflict;
	}
	if combined.contains("flood")
		|| combined.contains("landslide")
		|| combined.contains("derailment")
		|| combined.contains("plane crash")
	{
		return EventKind::Disaster;
	}

	EventKind::Other
}

/// Groups page titles into slices of at most `WIKIPEDIA_BATCH_SIZE`.
pub fn chunk_titles(titles: &[String]) -> Vec<Vec<String>> {
	titles
		.chunks(WIKIPEDIA_BATCH_SIZE)
		.map(<[String]>::to_vec)
		.collect()
}

/// Counts parsed events grouped by canonical [`EventKind`] string.
pub fn count_by_kind(events: &[ParsedWikipediaEvent]) -> BTreeMap<String, u64> {
	let mut map = BTreeMap::new();
	for ev in events {
		*map.entry(ev.kind.as_str().to_owned()).or_default() += 1;
	}
	map
}
