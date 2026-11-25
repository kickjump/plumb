use std::collections::BTreeMap;
use std::collections::BTreeSet;

use chrono::DateTime;
use chrono::Datelike;
use chrono::NaiveDate;
use chrono::Utc;
use reqwest::Url;
use serde::Deserialize;

use super::GroundCollection;
use super::MAX_CATALOGUE_BYTES;
use super::MAX_CATALOGUE_ITEMS;
use super::contains;
use crate::http_client::PoliteHttpClient;
use crate::types::BBox;
use crate::types::SourceRecord;

const EARTH_SEARCH: &str = "https://earth-search.aws.element84.com/v1/search";
const MAX_CATALOGUE_PAGES: usize = 16;
const SENTINEL_BUCKET: &str = "sentinel-cogs.s3.us-west-2.amazonaws.com";
const SENTINEL_CREDIT: &str = "Contains modified Copernicus Sentinel data";

#[derive(Clone, Copy)]
pub(super) enum Source {
	Sentinel2,
	Naip,
	Pdok,
}

impl Source {
	pub(super) const ALL: [Self; 3] = [Self::Sentinel2, Self::Naip, Self::Pdok];

	pub(super) fn parse(slug: &str) -> Result<Self, String> {
		match slug {
			"sentinel-2" => Ok(Self::Sentinel2),
			"naip" => Ok(Self::Naip),
			"pdok" => Ok(Self::Pdok),
			_ => Err("unsupported ground photo source".to_owned()),
		}
	}

	pub(super) fn record(self) -> SourceRecord {
		match self {
			Self::Pdok => SourceRecord {
				slug: "pdok".to_owned(),
				name: "PDOK annual RGB aerial mosaic".to_owned(),
				publisher: "Samenwerkingsverband Beeldmateriaal / PDOK".to_owned(),
				licence: "CC BY 4.0 (https://creativecommons.org/licenses/by/4.0/)".to_owned(),
				attribution_text: "Samenwerkingsverband Beeldmateriaal, via PDOK (CC BY 4.0)".to_owned(),
				terms_summary: "Open annual aerial mosaics under CC BY 4.0 and PDOK service usage rules. Atlas collects bounded WMS cut-outs on operator request.".to_owned(),
				url: "https://www.pdok.nl/ogc-webservices/-/article/pdok-luchtfoto-rgb-open-".to_owned(),
				kind: "imagery".to_owned(),
			},
			Self::Naip => SourceRecord {
				slug: "naip".to_owned(),
				name: "USDA NAIP aerial imagery".to_owned(),
				publisher: "USDA Farm Service Agency / Source Cooperative".to_owned(),
				licence: "Public domain with attribution".to_owned(),
				attribution_text: "USDA National Agriculture Imagery Program (NAIP), via Source Cooperative".to_owned(),
				terms_summary: "Public domain government imagery with attribution for uses and redistribution. The public mirror supplies dated quarter-quads as range-readable GeoTIFFs.".to_owned(),
				url: "https://registry.opendata.aws/naip/".to_owned(),
				kind: "imagery".to_owned(),
			},
			Self::Sentinel2 => SourceRecord {
				slug: "sentinel-2".to_owned(),
				name: "Sentinel-2 MSI".to_owned(),
				publisher: "European Union / ESA, catalogue by Element 84".to_owned(),
				licence: "Copernicus Sentinel Data Legal Notice".to_owned(),
				attribution_text: format!("{SENTINEL_CREDIT} [Year]"),
				terms_summary: "Open for reproduction, distribution, combination and adaptation with required source and year attribution. Earth Search is a best-effort public catalogue.".to_owned(),
				url: "https://ewds.climate.copernicus.eu/licences/ec-sentinel".to_owned(),
				kind: "imagery".to_owned(),
			},
		}
	}

	pub(super) fn credit(self, acquired: DateTime<Utc>) -> String {
		match self {
			Self::Sentinel2 => format!("{SENTINEL_CREDIT} {}", acquired.year()),
			Self::Naip | Self::Pdok => self.record().attribution_text,
		}
	}
}

pub(super) struct Scene {
	pub id: String,
	pub acquired: DateTime<Utc>,
	pub source: Source,
	pub raster: Raster,
	pub native_metres: f32,
}

pub(super) enum Raster {
	Cog {
		rgb: Vec<Url>,
		cloud_mask: Option<Url>,
	},
	Pdok {
		year: i32,
		through: DateTime<Utc>,
	},
}

#[derive(Deserialize)]
struct Search {
	features: Vec<Item>,
	#[serde(default)]
	links: Vec<SearchLink>,
	context: Option<SearchContext>,
}

#[derive(Deserialize)]
struct SearchContext {
	matched: usize,
}

#[derive(Deserialize)]
struct SearchLink {
	rel: String,
	href: String,
	method: Option<String>,
}

#[derive(Deserialize)]
struct Item {
	id: String,
	bbox: [f64; 4],
	properties: Properties,
	assets: Assets,
}

#[derive(Deserialize)]
struct Properties {
	datetime: DateTime<Utc>,
	#[serde(rename = "eo:cloud_cover")]
	cloud: f32,
}

#[derive(Deserialize)]
struct Assets {
	visual: Option<Asset>,
	scl: Option<Asset>,
}

#[derive(Deserialize)]
struct Asset {
	href: String,
}

pub(super) fn earliest() -> DateTime<Utc> {
	DateTime::from_timestamp(1_435_363_200, 0).expect("Sentinel-2 launch epoch fits UTC")
}

pub(super) fn naip_scene(request: &GroundCollection) -> Result<Scene, String> {
	let raw = request
		.scene
		.as_deref()
		.ok_or("NAIP requires --scene with one to four Source Cooperative quarter-quad IDs")?;
	let mut ids = raw.split(',').collect::<Vec<_>>();
	if !(1..=4).contains(&ids.len()) {
		return Err("NAIP requires one to four quarter-quads".to_owned());
	}
	ids.sort_unstable();
	ids.dedup();
	let mut parsed = ids
		.iter()
		.map(|id| naip_asset(id).ok_or("invalid NAIP quarter-quad ID"));
	let (acquired, native_metres, url) = parsed.next().ok_or("no NAIP quarter-quad ID")??;
	let mut rgb = vec![url];
	for asset in parsed {
		let (date, resolution, url) = asset?;
		if date != acquired || resolution.to_bits() != native_metres.to_bits() {
			return Err("NAIP quarter-quads must share one date and resolution".to_owned());
		}
		rgb.push(url);
	}
	if acquired.date_naive() < request.from.date_naive()
		|| acquired.date_naive() > request.to.date_naive()
	{
		return Err("NAIP capture date lies outside the requested interval".to_owned());
	}
	Ok(Scene {
		id: ids.join(","),
		acquired,
		source: Source::Naip,
		raster: Raster::Cog {
			rgb,
			cloud_mask: None,
		},
		native_metres,
	})
}

pub(super) fn pdok_scene(request: &GroundCollection) -> Result<Scene, String> {
	let year = request
		.scene
		.as_deref()
		.filter(|year| year.len() == 4 && year.bytes().all(|b| b.is_ascii_digit()))
		.and_then(|year| year.parse::<i32>().ok())
		.filter(|year| (2021..=2026).contains(year))
		.ok_or("PDOK requires --scene YEAR for a published 2021–2026 high-resolution layer")?;
	let date = |month, day, [hour, minute, second]: [u32; 3]| {
		NaiveDate::from_ymd_opt(year, month, day)
			.and_then(|date| date.and_hms_opt(hour, minute, second))
			.map(|time| time.and_utc())
			.ok_or("invalid PDOK mosaic year".to_owned())
	};
	let acquired = date(1, 1, [0, 0, 0])?;
	// The National Georegister records linked from the 2021–2026 WMS layers
	// publish this national data interval. They do not identify a cut-out's flights.
	let through = date(6, 1, [23, 59, 59])?;
	let coverage = BBox::new(3.1706, 50.5788, 7.4888, 53.6377)?;
	if request.to < acquired
		|| request.from > through
		|| !contains(coverage, request.overview.unwrap_or(request.detail))
	{
		return Err(
			"PDOK mosaic year or Netherlands footprint does not cover the request".to_owned(),
		);
	}
	Ok(Scene {
		id: format!("{year}_orthoHR"),
		acquired,
		source: Source::Pdok,
		raster: Raster::Pdok { year, through },
		native_metres: 0.08,
	})
}

fn naip_asset(id: &str) -> Option<(DateTime<Utc>, f32, Url)> {
	if !scene_id(id) {
		return None;
	}
	let parts: [&str; 7] = id.split('_').collect::<Vec<_>>().try_into().ok()?;
	let [state, "m", quad, corner, zone, gsd, date] = parts else {
		return None;
	};
	if state.len() != 2
		|| !state.bytes().all(|b| b.is_ascii_lowercase())
		|| quad.len() != 7
		|| !quad.bytes().all(|b| b.is_ascii_digit())
		|| !matches!(corner, "ne" | "nw" | "se" | "sw")
		|| zone.len() != 2
		|| !zone.bytes().all(|b| b.is_ascii_digit())
		|| date.len() != 8
		|| !date.bytes().all(|b| b.is_ascii_digit())
	{
		return None;
	}
	let acquired = NaiveDate::parse_from_str(date, "%Y%m%d").ok()?;
	let (resolution, directory) = match gsd {
		"030" => (0.3, "30cm"),
		"060" => (0.6, "60cm"),
		_ => return None,
	};
	let name = id.get(3..)?;
	let year = acquired.year();
	let prefix = quad.get(..5)?;
	let url = Url::parse(&format!(
		"https://data.source.coop/nthh/naip/{state}/{year}/{directory}/rgb/{prefix}/{name}.tif"
	))
	.ok()?;
	Some((acquired.and_hms_opt(0, 0, 0)?.and_utc(), resolution, url))
}

pub(super) fn scene_id(id: &str) -> bool {
	!id.is_empty()
		&& id.len() <= 120
		&& id
			.bytes()
			.all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

pub(super) async fn search(
	http: &PoliteHttpClient,
	source: Source,
	request: &GroundCollection,
) -> Result<Vec<Scene>, String> {
	match source {
		Source::Naip => return Ok(vec![naip_scene(request)?]),
		Source::Pdok => return Ok(vec![pdok_scene(request)?]),
		Source::Sentinel2 => {}
	}
	let url = Url::parse(EARTH_SEARCH).map_err(|error| error.to_string())?;
	search_sentinel(http, source, request, url).await
}

async fn search_sentinel(
	http: &PoliteHttpClient,
	source: Source,
	request: &GroundCollection,
	mut url: Url,
) -> Result<Vec<Scene>, String> {
	let bbox = request.overview.unwrap_or(request.detail);
	let extent = format!("{},{},{},{}", bbox.west, bbox.south, bbox.east, bbox.north);
	let dates = format!("{}/{}", request.from.to_rfc3339(), request.to.to_rfc3339());
	let limit = if request.scene.is_some() {
		1
	} else {
		MAX_CATALOGUE_ITEMS
	};
	let cloud_query = format!(
		r#"{{"eo:cloud_cover":{{"lte":{}}}}}"#,
		request.max_scene_cloud
	);
	url.query_pairs_mut()
		.append_pair("collections", "sentinel-2-l2a")
		.append_pair("bbox", &extent)
		.append_pair("datetime", &dates)
		.append_pair("query", &cloud_query)
		.append_pair("limit", &limit.to_string());
	if let Some(id) = &request.scene {
		url.query_pairs_mut().append_pair("ids", id);
	}
	let mut acquisitions: BTreeMap<_, (u32, f32, Scene)> = BTreeMap::new();
	let mut cursors = BTreeSet::new();
	let mut page = url.clone();
	let mut seen = 0;
	let mut matched = 0;
	for _ in 0..MAX_CATALOGUE_PAGES {
		let response = http
			.get_tile(page.as_str(), MAX_CATALOGUE_BYTES, |_| true)
			.await
			.map_err(|error| error.to_string())?;
		let search: Search = serde_json::from_slice(&response.body)
			.map_err(|error| format!("invalid imagery catalogue response: {error}"))?;
		if search.features.len() > limit {
			return Err("imagery catalogue exceeded the page size".to_owned());
		}
		seen += search.features.len();
		if let Some(context) = search.context {
			matched = matched.max(context.matched);
		}
		for item in search.features {
			let cloud = item.properties.cloud;
			let Some((platform, tile, version)) = sentinel_identity(&item.id) else {
				continue;
			};
			let key = (
				platform.to_owned(),
				tile.to_owned(),
				item.properties.datetime.timestamp(),
			);
			if acquisitions
				.get(&key)
				.is_none_or(|(best, ..)| version > *best)
				&& let Some(scene) = sentinel_scene(source, request, bbox, item)
			{
				acquisitions.insert(key, (version, cloud, scene));
			}
		}
		let Some(next) = search.links.iter().find(|link| link.rel == "next") else {
			if matched > seen {
				return Err("imagery catalogue did not return the whole window".to_owned());
			}
			let mut scenes: Vec<_> = acquisitions.into_values().collect();
			scenes.sort_by(|(_, a_cloud, a), (_, b_cloud, b)| {
				a_cloud
					.total_cmp(b_cloud)
					.then_with(|| a.acquired.cmp(&b.acquired))
					.then_with(|| a.id.cmp(&b.id))
			});
			return Ok(scenes.into_iter().map(|(_, _, scene)| scene).collect());
		};
		let cursor = search_cursor(&url, next)?;
		if !cursors.insert(cursor.clone()) {
			return Err("imagery catalogue repeated a page cursor".to_owned());
		}
		page = url.clone();
		page.query_pairs_mut().append_pair("next", &cursor);
	}
	Err(format!(
		"imagery catalogue exceeded {MAX_CATALOGUE_PAGES} pages. Narrow the area or date range"
	))
}

fn search_cursor(endpoint: &Url, link: &SearchLink) -> Result<String, String> {
	let next = endpoint
		.join(&link.href)
		.map_err(|error| error.to_string())?;
	if next.origin() != endpoint.origin()
		|| next.path() != endpoint.path()
		|| !next.username().is_empty()
		|| next.password().is_some()
		|| next.fragment().is_some()
		|| link.method.as_deref().is_some_and(|method| method != "GET")
	{
		return Err("unexpected imagery catalogue pagination address".to_owned());
	}
	let mut cursors = next.query_pairs().filter(|(name, _)| name == "next");
	match (cursors.next(), cursors.next()) {
		(Some((_, value)), None) if (1..=256).contains(&value.len()) => Ok(value.into_owned()),
		_ => Err("invalid imagery catalogue pagination cursor".to_owned()),
	}
}

pub(super) fn sentinel_identity(id: &str) -> Option<(&str, &str, u32)> {
	if !scene_id(id) {
		return None;
	}
	let fields: [&str; 5] = id.split('_').collect::<Vec<_>>().try_into().ok()?;
	let [platform, tile, _, version, "L2A"] = fields else {
		return None;
	};
	Some((platform, tile, version.parse().ok()?))
}

fn sentinel_scene(
	source: Source,
	request: &GroundCollection,
	bbox: BBox,
	item: Item,
) -> Option<Scene> {
	let [w, s, e, n] = item.bbox;
	let bounds = BBox::new(w, s, e, n).ok()?;
	let acquired = item.properties.datetime;
	if !contains(bounds, bbox)
		|| !(request.from..=request.to).contains(&acquired)
		|| !(0.0..=f32::from(request.max_scene_cloud)).contains(&item.properties.cloud)
		|| !scene_id(&item.id)
		|| request.scene.as_ref().is_some_and(|id| *id != item.id)
	{
		return None;
	}
	Some(Scene {
		raster: Raster::Cog {
			rgb: vec![sentinel_asset(
				&item.assets.visual?.href,
				&item.id,
				"TCI.tif",
			)?],
			cloud_mask: Some(sentinel_asset(&item.assets.scl?.href, &item.id, "SCL.tif")?),
		},
		native_metres: 10.0,
		id: item.id,
		acquired,
		source,
	})
}

fn sentinel_asset(raw: &str, scene: &str, filename: &str) -> Option<Url> {
	let url = Url::parse(raw).ok()?;
	let suffix = format!("/{scene}/{filename}");
	(url.scheme() == "https"
		&& url.host_str() == Some(SENTINEL_BUCKET)
		&& url.port().is_none()
		&& url.username().is_empty()
		&& url.password().is_none()
		&& url.query().is_none()
		&& url.fragment().is_none()
		&& url.path().starts_with("/sentinel-s2-l2a-cogs/")
		&& url.path().ends_with(&suffix))
	.then_some(url)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[tokio::test]
	async fn search_considers_older_clear_scenes_and_keeps_one_processing_version() {
		use leptoskit_axum::axum::Json;
		use leptoskit_axum::axum::Router;
		use leptoskit_axum::axum::extract::Query;
		use leptoskit_axum::axum::routing::get;
		use serde_json::json;

		let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
		let endpoint =
			Url::parse(&format!("http://{}/search", listener.local_addr().unwrap())).unwrap();
		let page_endpoint = endpoint.clone();
		let router = Router::new().route("/search", get(move |Query(query): Query<std::collections::HashMap<String, String>>| {
			let mut next = page_endpoint.clone();
			async move {
				let item = |id, datetime, cloud| json!({
					"id": id, "bbox": [34.0, 31.0, 35.0, 32.0],
					"properties": {"datetime": datetime, "eo:cloud_cover": cloud},
					"assets": {
						"visual": {"href": format!("https://{SENTINEL_BUCKET}/sentinel-s2-l2a-cogs/a/{id}/TCI.tif")},
						"scl": {"href": format!("https://{SENTINEL_BUCKET}/sentinel-s2-l2a-cogs/a/{id}/SCL.tif")},
					}
				});
				let (features, links) = if query.contains_key("next") {
					(vec![
						item("S2B_36RXV_20230912_0_L2A", "2023-09-12T08:31:35.197Z", 1),
						item("S2B_36RXV_20230912_1_L2A", "2023-09-12T08:31:35.196Z", 2),
					], vec![])
				} else {
					next.query_pairs_mut().append_pair("next", "older");
					(vec![item("S2B_36RXV_20231231_0_L2A", "2023-12-31T08:31:32Z", 80)],
						vec![json!({"rel": "next", "href": next.as_str(), "method": "GET"})])
				};
				Json(json!({"features": features, "links": links}))
			}
		}));
		let server = tokio::spawn(async move {
			leptoskit_axum::axum::serve(listener, router).await.unwrap();
		});
		let temp = tempfile::tempdir().unwrap();
		let mut config = crate::http_client::HttpClientConfig::default_config().unwrap();
		config.cache_dir = temp.path().into();
		let http = PoliteHttpClient::new(config).unwrap();
		let at = |value: &str| value.parse::<DateTime<Utc>>().unwrap();
		let request = GroundCollection {
			source: "sentinel-2".to_owned(),
			detail: BBox::new(34.34, 31.31, 34.60, 31.49).unwrap(),
			overview: None,
			from: at("2023-01-01T00:00:00Z"),
			to: at("2023-12-31T23:59:59Z"),
			limit: 2,
			max_scene_cloud: 10,
			scene: None,
		};
		let selected = search_sentinel(&http, Source::Sentinel2, &request, endpoint).await;
		server.abort();
		assert_eq!(
			selected
				.unwrap()
				.iter()
				.map(|scene| scene.id.as_str())
				.collect::<Vec<_>>(),
			["S2B_36RXV_20230912_1_L2A"]
		);
	}

	#[test]
	fn naip_acquisition_ignores_quad_order_and_duplicate_ids() {
		let at = |value: &str| value.parse::<DateTime<Utc>>().unwrap();
		let a = "tx_m_2509707_ne_14_060_20241014";
		let b = "tx_m_2509707_nw_14_060_20241014";
		let mut request = GroundCollection {
			source: "naip".to_owned(),
			detail: BBox::new(-97.2, 25.9, -97.1, 26.0).unwrap(),
			overview: None,
			from: at("2024-10-14T00:00:00Z"),
			to: at("2024-10-14T23:59:59Z"),
			limit: 1,
			max_scene_cloud: 100,
			scene: Some(format!("{a},{b}")),
		};
		let reference = naip_scene(&request).unwrap();
		request.scene = Some(format!("{b},{a},{a}"));
		assert_eq!(naip_scene(&request).unwrap().id, reference.id);
	}

	#[test]
	fn pdok_preserves_the_published_acquisition_window() {
		let day = |month, day| {
			NaiveDate::from_ymd_opt(2024, month, day)
				.unwrap()
				.and_hms_opt(0, 0, 0)
				.unwrap()
				.and_utc()
		};
		let mut request = GroundCollection {
			source: "pdok".to_owned(),
			detail: BBox::new(4.45, 51.90, 4.51, 51.94).unwrap(),
			overview: None,
			from: day(5, 30),
			to: day(6, 2),
			limit: 1,
			max_scene_cloud: 100,
			scene: Some("2024".to_owned()),
		};
		let scene = pdok_scene(&request).unwrap();
		let Raster::Pdok { through, .. } = scene.raster else {
			panic!("expected PDOK")
		};
		assert_eq!(scene.acquired, day(1, 1));
		assert_eq!(through.date_naive(), day(6, 1).date_naive());
		request.from = day(6, 2);
		assert!(pdok_scene(&request).is_err());
	}

	#[test]
	fn aerial_asset_is_keyless_and_keeps_the_flight_date() {
		let asset = "tx_m_2509707_ne_14_060_20241014";
		let (day, metres, url) = naip_asset(asset).unwrap();
		assert_eq!(
			day.date_naive(),
			NaiveDate::from_ymd_opt(2024, 10, 14).unwrap()
		);
		assert!((metres - 0.6).abs() < f32::EPSILON);
		assert_eq!(url.host_str(), Some("data.source.coop"));
		assert!(
			url.path()
				.ends_with("/25097/m_2509707_ne_14_060_20241014.tif")
		);
		assert!(naip_asset("tx_m_../../path_ne_14_060_20241014").is_none());
		assert!(naip_asset("tx_m_2509707_ne_14_060_20241035").is_none());
	}

	#[test]
	fn sentinel_assets_must_be_on_the_public_bucket() {
		let scene = "S2B_36RXV_20231012_0_L2A";
		let asset = format!(
			"https://{SENTINEL_BUCKET}/sentinel-s2-l2a-cogs/36/R/XV/2023/10/{scene}/TCI.tif"
		);
		assert!(sentinel_asset(&asset, scene, "TCI.tif").is_some());
		assert!(sentinel_asset(&format!("{asset}?redirect=anything"), scene, "TCI.tif").is_none());
		assert!(
			sentinel_asset(
				&asset.replace(SENTINEL_BUCKET, "example.invalid"),
				scene,
				"TCI.tif"
			)
			.is_none()
		);
	}
}
