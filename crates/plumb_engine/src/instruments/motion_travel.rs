//! `motion.travel`: what speed is needed to get from one place to another in a given time, and
//! which kinds of traveller can manage it?
//!
//! # Method
//!
//! The straight-line distance is the great-circle distance (haversine formula). Ground travel
//! follows a route longer than the straight line by the *route factor* (default 1.25, typical of
//! city streets; Boscoe, Henry & Zdeb, 2012, *The Professional Geographer*); aircraft fly
//! [`AIR_ROUTE_FACTOR`] times the straight line. The speed required is distance divided by the time
//! left after any fixed delays. Each kind of traveller has a ceiling on average speed over the
//! time available, taken from world records for people and top published speeds for vehicles
//! (see [`MODES`]).

use crate::error::EngineError;
use crate::error::Result;
use crate::finding::Fact;
use crate::finding::Finding;
use crate::finding::FindingBuilder;
use crate::finding::Margin;
use crate::finding::Verdict;
use crate::geo::GeoPoint;
use crate::geo::GeometryRole;
use crate::geo::Path;
use crate::geo::bearing;
use crate::geo::destination;
use crate::geo::distance;
use crate::geo::marker;
use crate::geo::ring;
use crate::input::InputSpec;
use crate::input::Resolved;
use crate::input::Source;
use crate::instrument::Formula;
use crate::instrument::InstrumentId;
use crate::instrument::InstrumentSpec;
use crate::instruments::place_inputs;
use crate::instruments::wikipedia;
use crate::math::interp;
use crate::math::ln;
use crate::unit::Unit;

/// The ceilings are records, which fall: marathon records, for example, have been lowered by about
/// half a percent at a time. A performance equal to a record is real, and a table can lag behind
/// the latest one, so the ceiling is the record plus this allowance (1%).
pub const RECORD_HEADROOM: f64 = 1.01;

/// How much longer than the straight line an aircraft's route is.
pub const AIR_ROUTE_FACTOR: f64 = 1.05;

/// The table row for a record: how long it took and the speed it worked out to, `metres / seconds`,
/// worked out where it is written rather than rounded by hand, so the ceiling is the record itself
/// and not a figure a digit or two off it.
const fn record(seconds: f64, metres: f64) -> (f64, f64) {
	(seconds, metres / seconds)
}

/// One kind of traveller and the best average speed it can hold over a given time.
#[derive(Debug, Clone, Copy)]
pub struct Mode {
	/// The code used for the `mode` input.
	pub code: u8,
	/// Plain name.
	pub name: &'static str,
	/// Whether it follows ground routes (uses the route factor).
	pub ground: bool,
	/// Table of (duration in seconds, best average speed in m/s). Linear in log-duration between rows.
	/// A row taken from a record is written with `record`, so its speed is the record's own
	/// distance over its own time; the other rows are estimates and give the speed directly.
	pub ceiling: &'static [(f64, f64)],
	/// Where the figures come from.
	pub source: &'static str,
	/// Link.
	pub url: &'static str,
}

/// The kinds of traveller, slowest first.
pub const MODES: [Mode; 7] = [
	Mode {
		code: 1,
		name: "a walker",
		ground: true,
		ceiling: &[
			(300.0, 4.9),
			record(4570.0, 20_000.0),
			record(12_753.0, 50_000.0),
			(43_200.0, 2.8),
			(172_800.0, 1.8),
		],
		source: "Race-walking world records (20 km in 1:16:10, Toshikazu Yamanishi, Kobe, 16 February 2025, ratified by World Athletics: https://worldathletics.org/news/press-releases/ratified-world-records-chebet-duplantis-ingebrigtsen-yamanishi ; 50 km in 3:32:33, Yohann Diniz, Zürich, 15 August 2014); the other values are the engine's estimate",
		url: "https://en.wikipedia.org/wiki/List_of_world_records_in_athletics",
	},
	Mode {
		code: 2,
		name: "a runner",
		ground: true,
		ceiling: &[
			record(9.58, 100.0),
			record(19.19, 200.0),
			record(43.03, 400.0),
			record(100.91, 800.0),
			record(206.0, 1500.0),
			record(755.36, 5_000.0),
			record(1571.0, 10_000.0),
			record(7170.0, 42_195.0),
			record(21_935.0, 100_000.0),
			record(86_400.0, 319_614.0),
		],
		source: "Athletics world records as listed on Wikipedia in November 2026: 100 m 9.58 s, 200 m 19.19 s, 400 m 43.03 s, 800 m 1:40.91, 1500 m 3:26.00, 5000 m 12:35.36, 10 000 m 26:11.00, marathon 1:59:30 (Sabastian Sawe, London, 26 April 2026, ratified by World Athletics: https://worldathletics.org/news/press-releases/ratified-world-records-sawe-ehammer-charlton-mcrae-yan-duplantis-assefa), 100 km 6:05:35 (Aleksandr Sorokin, Vilnius, 14 May 2023), 24 hours 319.614 km (Aleksandr Sorokin, Verona, September 2022, an IAU record). Records fall: the table is only as new as that check",
		url: "https://en.wikipedia.org/wiki/List_of_world_records_in_athletics",
	},
	Mode {
		code: 3,
		name: "a cyclist",
		ground: true,
		ceiling: &[
			record(8.857, 200.0),
			record(55.433, 1000.0),
			record(238.85, 4000.0),
			record(3_600.0, 56_792.0),
			(86_400.0, 10.5),
		],
		source: "UCI track cycling world records as listed on Wikipedia in November 2026: flying 200 m 8.857 s (Matthew Richardson, Konya, 15 August 2025), standing 1 km 55.433 s (Jeffrey Hoogland, Aguascalientes, 31 October 2023), 4 km individual pursuit 3:58.850 (Jonathan Milan, Shanghai, 16 October 2026), hour record 56.792 km (Filippo Ganna, Grenchen, 8 October 2022); the 24-hour value is the engine's estimate. Not re-read on the UCI's own pages",
		url: "https://en.wikipedia.org/wiki/List_of_world_records_in_track_cycling",
	},
	Mode {
		code: 4,
		name: "a car",
		ground: true,
		ceiling: &[(60.0, 45.0), (86_400.0, 45.0)],
		source: "Engine's choice: about 160 km/h average over a journey, above any normal legal road speed",
		url: "https://en.wikipedia.org/wiki/Speed_limits_by_country",
	},
	Mode {
		code: 5,
		name: "a train",
		ground: true,
		ceiling: &[(60.0, 120.0), (86_400.0, 120.0)],
		source: "Fastest commercial service: Shanghai maglev, 431 km/h top speed",
		url: "https://en.wikipedia.org/wiki/Shanghai_maglev_train",
	},
	Mode {
		code: 6,
		name: "an airliner",
		ground: false,
		ceiling: &[(60.0, 300.0), (86_400.0, 300.0)],
		source: "Cruise about Mach 0.85 (255 m/s) plus a strong jet-stream tailwind",
		url: "https://en.wikipedia.org/wiki/Cruise_(aeronautics)",
	},
	Mode {
		code: 7,
		name: "a supersonic aircraft",
		ground: false,
		ceiling: &[(60.0, 980.0), (86_400.0, 980.0)],
		source: "Concorde cruised at 600 m/s; the SR-71 reached about 980 m/s (3 530 km/h)",
		url: "https://en.wikipedia.org/wiki/Lockheed_SR-71_Blackbird",
	},
];

impl Mode {
	/// Best average speed this mode can hold for `duration` seconds, m/s.
	pub fn ceiling_at(&self, duration: f64) -> f64 {
		let table: Vec<(f64, f64)> = self.ceiling.iter().map(|&(t, v)| (ln(t), v)).collect();
		interp(&table, ln(duration.max(1.0))) * RECORD_HEADROOM
	}
}

pub(crate) fn spec() -> InstrumentSpec {
	let mut inputs = place_inputs("from", "Start", 51.5074, -0.1278);
	inputs.extend(place_inputs("to", "End", 51.5033, -0.1195));
	inputs.extend([
		InputSpec::setting("time_available", "Time available", Unit::Minute, (1.0, 1.0e7), 1800.0)
			.help("How long the journey took, from leaving the start to arriving at the end."),
		InputSpec::quantity("time_lost", "Time spent not moving", Unit::Second, (0.0, 1.0e6), (0.0, 0.0, 0.0))
			.help("Time at stops, security checks, boarding or waiting that is not available for moving.")
			.source(Source::note("A choice by the person asking; zero means no time lost")),
		InputSpec::quantity("route_factor", "How much longer the route is than the straight line", Unit::Ratio, (1.0, 5.0), (1.0, 1.25, 1.6))
			.help("Roads and paths wind. 1 means perfectly straight; city streets are about 1.25 on average. Aircraft are fixed at 1.05.")
			.source(Source::new("Boscoe, Henry & Zdeb (2012), The Professional Geographer: circuity of US road networks", "https://www.tandfonline.com/doi/abs/10.1080/00330124.2012.700499")),
		InputSpec::setting("verified_speed_limit", "Verified top speed for the actual traveller", Unit::MetrePerSecond, (0.0, 1.0e6), 0.0)
			.help("Zero means unknown. Supply a documented ground-speed upper bound including favourable conditions. Choose the specific mode it applies to."),
		InputSpec::setting("mode", "How the traveller moved", Unit::Count, (0.0, 7.0), 0.0)
			.help("0 any (find the slowest that could do it), 1 walking, 2 running, 3 cycling, 4 car, 5 train, 6 airliner, 7 supersonic aircraft."),
	]);
	InstrumentSpec {
		id: InstrumentId::MotionTravel,
		title: "Could they get there in time?".to_owned(),
		question: "What average speed does it take to get from one place to another in the time available, and which kinds of traveller can manage it?".to_owned(),
		claim: "The journey could be made in the time available by the stated kind of traveller (or by any kind, if none is stated).".to_owned(),
		inputs,
		limits: vec![
			"Real routes are not known: a single route factor stands in for them, and traffic, hills, terrain and closures are ignored.".to_owned(),
			"Reference speeds combine records and estimates. They describe how unusual a journey would be. Only a verified speed bound for the stated traveller can rule it out, using the straight-line distance in the claim's favour.".to_owned(),
			"Time to reach a station, an airport or a vehicle is only counted if you enter it as time spent not moving.".to_owned(),
			"Mixed journeys (run, then ride) are not modelled: pick the one kind that does the most of it.".to_owned(),
			"Acceleration, braking and fatigue beyond the duration-based ceiling are ignored.".to_owned(),
		],
		formulas: vec![
			Formula::new("d = 2R·asin √(sin²(Δφ/2) + cos φ₁ cos φ₂ sin²(Δλ/2))", "Distance between two points on a sphere (haversine)", wikipedia("Haversine_formula")),
			Formula::new("v = d · route factor / (T − lost)", "Average speed the journey needs", wikipedia("Speed")),
		],
	}
}

pub(crate) fn run(r: &Resolved, limits: &[String]) -> Result<Finding> {
	let (la1, lo1) = (r.v("from_latitude"), r.v("from_longitude"));
	let (la2, lo2) = (r.v("to_latitude"), r.v("to_longitude"));
	let total = r.v("time_available");
	let lost = r.v("time_lost");
	let route = r.v("route_factor");
	// Already a whole number: a fraction was rounded when the inputs were checked.
	let mode_code = r.v("mode");
	if total <= lost {
		return Err(EngineError::inconsistent(
			"the time not spent moving is as long as, or longer than, the time available",
		));
	}
	let moving = total - lost;
	let straight = distance(la1, lo1, la2, lo2);
	let verified = r.v("verified_speed_limit");
	if verified > 0.0 && mode_code == 0.0 {
		return Err(EngineError::inconsistent(
			"a verified speed limit needs a specified travel mode",
		));
	}
	if straight <= 0.0 {
		return Err(EngineError::inconsistent(
			"coincident endpoints give no lower bound on journey length",
		));
	}

	let sp = spec();
	let mut b = FindingBuilder::new(InstrumentId::MotionTravel, &sp.claim);
	b.fact(Fact::new(
		"straight_distance",
		"Straight-line distance",
		straight,
		Unit::Kilometre,
	));
	b.fact(Fact::new(
		"moving_time",
		"Time available for moving",
		moving,
		Unit::Minute,
	));

	// Per-mode utilisation.
	let mut rows = Vec::new();
	for m in MODES {
		let factor = if m.ground { route } else { AIR_ROUTE_FACTOR };
		let need = straight * factor / moving;
		let cap = m.ceiling_at(moving);
		rows.push((m, factor, need, cap, need / cap));
		b.fact(Fact::new(
			&format!("utilisation_{}", m.code),
			&format!("Share of {}'s reference speed this journey needs", m.name),
			need / cap,
			Unit::Fraction,
		));
	}
	let chosen = if mode_code >= 1.0 {
		rows.iter()
			.find(|row| (f64::from(row.0.code) - mode_code).abs() < 0.5)
			.copied()
	} else {
		rows.iter()
			.copied()
			.min_by(|a, c| a.4.partial_cmp(&c.4).unwrap_or(core::cmp::Ordering::Equal))
	};
	let Some((mode, factor, need, cap, util)) = chosen else {
		return Err(EngineError::inconsistent(
			"the travel mode must be between 0 and 7",
		));
	};
	let slowest_ok = rows.iter().find(|row| row.4 <= 1.0).map(|row| row.0.name);
	b.margin(
		Margin::new(
			&format!(
				"Average speed needed against the reference speed for {}",
				mode.name
			),
			need,
			cap,
			Unit::MetrePerSecond,
		)
		.as_estimate(),
	);
	if verified > 0.0 {
		b.margin(Margin::new(
			"Straight-line speed against verified ground-speed limit",
			straight / moving,
			verified,
			Unit::MetrePerSecond,
		));
		b.fact(Fact::new(
			"verified_speed_limit",
			"Verified upper bound supplied for the traveller",
			verified,
			Unit::MetrePerSecond,
		));
	}
	b.fact(Fact::new(
		"required_speed",
		"Average speed the journey needs",
		need,
		Unit::MetrePerSecond,
	));
	b.fact(Fact::new(
		"speed_ceiling",
		"Reference speed for this kind of traveller over this time",
		cap,
		Unit::MetrePerSecond,
	));
	b.fact(Fact::new(
		"route_length",
		"Length of the route used",
		straight * factor,
		Unit::Kilometre,
	));

	b.assume(
		Some("route_factor"),
		&format!(
			"The route is {} times the straight line.",
			crate::unit::sig4(factor)
		),
	);
	b.assume(
		None,
		&format!(
			"The reference speed for {} is {}: {}.",
			mode.name,
			Unit::MetrePerSecond.show(cap),
			mode.source
		),
	);
	b.assume(
		None,
		"The traveller moves at a steady average speed for the whole time available.",
	);

	b.difficulty("Distance", "The farther apart the places, the more speed a fixed time demands. Speed needed is distance divided by time.", util.clamp(0.1, 2.0));
	b.difficulty("Winding routes", "Roads and paths are longer than the straight line, so the real distance to cover is bigger than a map's ruler distance.", (factor - 1.0).max(0.05));
	b.difficulty("Human limits", "A person's best average speed falls the longer they go: the 100 metres record is 10.4 m/s but the marathon record is 5.8 m/s and a day's running about 3.5 m/s.", if mode.code <= 3 { 0.5 } else { 0.05 });

	b.geometry.paths.push(Path {
		role: GeometryRole::Route,
		label: "Straight-line route".to_owned(),
		points: (0..=40)
			.map(|i| {
				let f = f64::from(i) / 40.0;
				let p = destination(la1, lo1, bearing(la1, lo1, la2, lo2), straight * f);
				GeoPoint::from_rad(p.0, p.1, 0.0, moving * f)
			})
			.collect(),
	});
	b.geometry.rings.push(ring(
		GeometryRole::Reach,
		format!("Reach at the reference speed for {}", mode.name),
		la1,
		lo1,
		cap * moving / factor,
		0.0,
	));
	b.geometry
		.points
		.push(marker(GeometryRole::Place, "Start", la1, lo1, 0.0, 0.0));
	b.geometry
		.points
		.push(marker(GeometryRole::Place, "End", la2, lo2, 0.0, moving));

	let any = mode_code < 1.0;
	let summary = move |verdict: Verdict, _m: &[Margin]| {
		let base = format!(
			"The journey is {} in a straight line ({} by the route used) and takes an average of {} to do in {}",
			Unit::Kilometre.show(straight),
			Unit::Kilometre.show(straight * factor),
			Unit::MetrePerSecond.show(need),
			Unit::Minute.show(moving)
		);
		match (verdict, any) {
			(Verdict::Holds | Verdict::Strained, true) => {
				format!(
					"{base}. The slowest mode whose reference speed fits is {}.",
					slowest_ok.unwrap_or(mode.name)
				)
			}
			(Verdict::Holds | Verdict::Strained, false) => {
				format!(
					"{base}. This fits the reference speed of {} for {}.",
					Unit::MetrePerSecond.show(cap),
					mode.name
				)
			}
			(Verdict::Breaks, _) => {
				format!(
					"{base}. Even the straight-line speed exceeds the verified limit of {}.",
					Unit::MetrePerSecond.show(verified)
				)
			}
			(Verdict::CantTell, _) => {
				format!(
					"{base}. The required average exceeds the reference speed of {} for {}. The reference speed alone cannot rule it out.",
					Unit::MetrePerSecond.show(cap),
					mode.name
				)
			}
		}
	};
	Ok(b.finish(summary, limits, r))
}
