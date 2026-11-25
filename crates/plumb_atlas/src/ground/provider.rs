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
	let ids = raw.split(',').collect::<Vec<_>>();
	if !(1..=4).contains(&ids.len()) {
		return Err("NAIP requires one to four quarter-quads".to_owned());
	}
	let mut parsed = ids
		.iter()
		.map(|id| naip_asset(id).ok_or("invalid NAIP quarter-quad ID"));
	let (acquired, native_metres, url) = parsed.next().ok_or("no NAIP quarter-quad ID")??;
	let mut rgb = vec![url];
	for asset in parsed {
		let (date, resolution, url) = asset?;
		if date != acquired || resolution.to_bits() != native_metres.to_bits() || rgb.contains(&url)
		{
			return Err(
				"NAIP quarter-quads must be distinct and share one date and resolution".to_owned(),
			);
		}
		rgb.push(url);
	}
	if acquired.date_naive() < request.from.date_naive()
		|| acquired.date_naive() > request.to.date_naive()
	{
		return Err("NAIP capture date lies outside the requested interval".to_owned());
	}
	Ok(Scene {
		id: raw.to_owned(),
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
	let bbox = request.overview.unwrap_or(request.detail);
	let extent = format!("{},{},{},{}", bbox.west, bbox.south, bbox.east, bbox.north);
	let dates = format!("{}/{}", request.from.to_rfc3339(), request.to.to_rfc3339());
	let limit = if request.scene.is_some() {
		1
	} else {
		MAX_CATALOGUE_ITEMS
	};
	let mut url = Url::parse(EARTH_SEARCH).map_err(|error| error.to_string())?;
	url.query_pairs_mut()
		.append_pair("collections", "sentinel-2-l2a")
		.append_pair("bbox", &extent)
		.append_pair("datetime", &dates)
		.append_pair("limit", &limit.to_string());
	if let Some(id) = &request.scene {
		url.query_pairs_mut().append_pair("ids", id);
	}
	let response = http
		.get_tile(url.as_str(), MAX_CATALOGUE_BYTES, |_| true)
		.await
		.map_err(|error| error.to_string())?;
	let Search { mut features } = serde_json::from_slice(&response.body)
		.map_err(|error| format!("invalid imagery catalogue response: {error}"))?;
	if features.len() > MAX_CATALOGUE_ITEMS {
		return Err("imagery catalogue exceeded the item limit".to_owned());
	}
	features.sort_by(|a, b| {
		a.properties
			.cloud
			.total_cmp(&b.properties.cloud)
			.then_with(|| a.properties.datetime.cmp(&b.properties.datetime))
			.then_with(|| a.id.cmp(&b.id))
	});
	Ok(features
		.into_iter()
		.filter_map(|item| sentinel_scene(source, request, bbox, item))
		.collect())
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
