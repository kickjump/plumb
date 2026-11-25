//! `route.time`: could a person or vehicle have covered a route of a given length in the time
//! available, once a departure delay is taken off?
//!
//! # How it differs from `motion.travel`
//!
//! `motion.travel` is given two places and guesses the route from the straight line. This takes the
//! length of the route actually travelled (a map service measures it along the roads that existed
//! on the day) and does no geometry of its own: the caller draws the route. It also says more about
//! the speed. For the mode and the kind of road it reports three speeds side by side:
//!
//! * the speed the claim **requires**: route length divided by the time left for moving;
//! * the speed that is **typical** for that mode on that road, with its range;
//! * the **most that is credible** for an ordinary journey (the fastest an ordinary person or an
//!   ordinary vehicle would average over a whole route), and the **fastest documented** (a record,
//!   which is all the verdict counts as impossible above).
//!
//! # The verdict
//!
//! The margin compares the speed the claim requires with the most that is credible. A claim between
//! that and the fastest documented speed is *Can't tell*: it needs a record-level effort or an
//! unusually fast journey, which is unlikely but has happened. Only a claim above the fastest
//! documented speed (and above it even if the map's length is the lowest plausible) *Breaks*.
//!
//! The fastest documented speed for walking, running and cycling comes from the record tables of
//! `motion.travel` ([`crate::instruments::motion_travel::MODES`]). For vehicles it is a documented
//! extreme where one was found (the Cannonball Run record for a car on motorways) and otherwise an
//! estimate, which the table says.

use crate::error::EngineError;
use crate::error::Result;
use crate::finding::Fact;
use crate::finding::Finding;
use crate::finding::FindingBuilder;
use crate::finding::Margin;
use crate::finding::Verdict;
use crate::input::InputSpec;
use crate::input::Resolved;
use crate::input::Source;
use crate::instrument::Formula;
use crate::instrument::InstrumentId;
use crate::instrument::InstrumentSpec;
use crate::instruments::motion_travel::MODES;
use crate::instruments::wikipedia;
use crate::unit::Unit;
use crate::unit::duration;
use crate::unit::pct;
use crate::unit::sig4;

/// The kinds of traveller, in the order of the `mode` input.
pub const MODE_NAMES: [&str; 5] = [
	"a walker",
	"a runner",
	"a cyclist",
	"a car or van",
	"a heavy lorry",
];

/// The kinds of road, in the order of the `road_type` input.
pub const ROAD_NAMES: [&str; 3] = [
	"busy city streets",
	"ordinary roads outside cities",
	"motorways",
];

/// Speeds for one kind of traveller on one kind of road, m/s.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Speeds {
	/// The lowest, usual and highest typical average over a whole route.
	pub typical: (f64, f64, f64),
	/// The most an ordinary journey averages over a whole route.
	pub credible: f64,
	/// The fastest average documented (or, where none was found, estimated).
	pub record: f64,
}

/// The Cannonball Run record, May 2020: about 2 813 miles (4 527 km) in 25 h 39 min. The page that
/// lists it gives the distance as "about 2 813 miles" in one place and "just over 2 800 miles" in
/// another, so the speed is good to about half a percent.
const CANNONBALL_RECORD: f64 = 4_527_000.0 / 92_340.0;

/// Typical, credible and record average speeds for vehicles, `[mode - 4][road - 1]`. Every figure
/// that is not a documented record is the engine's own estimate, widened, and says so in
/// [`vehicle_source`].
const VEHICLES: [[Speeds; 3]; 2] = [
	// A car or van.
	[
		Speeds {
			typical: (3.0, 5.5, 8.0),
			credible: 14.0,
			record: 25.0,
		},
		Speeds {
			typical: (12.0, 17.0, 22.0),
			credible: 27.0,
			record: 38.0,
		},
		Speeds {
			typical: (22.0, 27.0, 31.0),
			credible: 36.0,
			record: CANNONBALL_RECORD,
		},
	],
	// A heavy lorry.
	[
		Speeds {
			typical: (2.5, 4.0, 6.0),
			credible: 10.0,
			record: 16.0,
		},
		Speeds {
			typical: (10.0, 16.0, 20.0),
			credible: 22.0,
			record: 30.0,
		},
		Speeds {
			typical: (18.0, 22.0, 25.0),
			credible: 27.0,
			record: 33.0,
		},
	],
];

/// Typical and credible speeds of a person on foot or on a bicycle (road type does not matter),
/// `[mode - 1]`. The record comes from the record tables of `motion.travel`.
const PEOPLE: [((f64, f64, f64), f64); 3] = [
	((1.07, 1.34, 1.50), 2.0),
	((2.2, 2.8, 3.5), 4.5),
	((3.5, 5.0, 6.5), 9.0),
];

/// The speeds for a mode (1 to 5) on a road type (1 to 3) over a journey of `duration` seconds.
pub fn speeds(mode: usize, road: usize, duration: f64) -> Speeds {
	if mode <= 3 {
		let (typical, credible) = PEOPLE[mode - 1];
		let record = MODES[mode - 1].ceiling_at(duration);
		return Speeds {
			typical,
			credible: credible.min(record),
			record,
		};
	}
	VEHICLES[mode - 4][road - 1]
}

fn vehicle_source() -> Vec<Source> {
	vec![
		Source::new(
			"Cannonball Run challenge: the record, May 2020, 25 h 39 min for about 2 813 miles, 110 mph (the car-on-motorways record)",
			"https://en.wikipedia.org/wiki/Cannonball_Run_challenge",
		),
		Source::note(
			"Every other vehicle speed is the engine's own estimate, not a published figure, and its range is deliberately wide: typical averages over a whole route, the most an ordinary journey averages (about the legal limit for the road, less stops), and the fastest an extreme journey could average",
		),
	]
}

pub(crate) fn spec() -> InstrumentSpec {
	let people_source = || {
		vec![
			Source::new(
				"FHWA, Manual on Uniform Traffic Control Devices: pedestrian clearance timed at 3.5 ft/s (1.07 m/s), a slow walker's speed; the typical figures here are the engine's estimate",
				"https://ops.fhwa.dot.gov/publications/fhwahop08024/chapter5.htm",
			),
			Source::note(
				"Typical and credible speeds of people on foot and on a bicycle are the engine's own estimates, widened; the fastest documented speeds are the world records in motion.travel",
			),
		]
	};
	let mut mode = InputSpec::setting(
		"mode",
		"How the traveller moved",
		Unit::Count,
		(1.0, 5.0),
		4.0,
	)
	.help("1 walking, 2 running, 3 cycling, 4 car or van, 5 heavy lorry.");
	mode.sources.extend(people_source());
	mode.sources.extend(vehicle_source());
	InstrumentSpec {
		id: InstrumentId::RouteTime,
		title: "Could the route be covered in that time?".to_owned(),
		question: "What average speed does it take to cover a route of this length in the time available, and how does that compare with what is typical, what is credible and what is the fastest ever documented for this kind of traveller on this kind of road?".to_owned(),
		claim: "A traveller of the stated kind could have covered the route in the time available, once any time lost before setting off is taken away.".to_owned(),
		inputs: vec![
			InputSpec::setting("route_length", "Length of the route", Unit::Kilometre, (1.0, 4.0e7), 10_000.0)
				.help("How long the route actually travelled is, measured along the roads or paths as they were on the day. A map service gives this; it is not the straight-line distance.")
				.source(Source::note("Supplied by the caller from a map; the engine does no geometry of its own")),
			InputSpec::quantity("route_length_tolerance", "How much shorter the real path could be", Unit::Fraction, (0.0, 0.5), (0.0, 0.02, 0.10))
				.help("The path actually taken may be shorter than the measured route: a corner cut, a straighter lane, a shortcut the map does not know. This is the most it could be shorter by, as a share of the length.")
				.source(Source::note("The engine's own allowance; map-measured route lengths are rarely wrong by more than a few percent, but a shortcut can be larger")),
			InputSpec::setting("time_available", "Time available", Unit::Minute, (1.0, 1.0e7), 1800.0)
				.help("How long the journey took, from the clock starting to arriving at the end."),
			InputSpec::quantity("departure_delay", "Time before moving", Unit::Second, (0.0, 1.0e6), (0.0, 0.0, 0.0))
				.help("Time at the start, or at stops, that is not spent moving: getting ready, loading, waiting for a signal. It is taken off the time available.")
				.source(Source::note("A choice by the person asking; zero means no time lost")),
			mode,
			InputSpec::setting("road_type", "Kind of road", Unit::Count, (1.0, 3.0), 3.0)
				.help("1 busy city streets, 2 ordinary roads outside cities, 3 motorways. It sets how fast a car or a lorry can average; walking, running and cycling are not affected by it.")
				.source(Source::note("The engine's own grouping of roads")),
		],
		limits: vec![
			"Speeds are averages over a whole route held for the whole time: acceleration, braking, junctions, traffic, hills, weather and fatigue are only in the ranges, not worked out.".to_owned(),
			"Typical and credible speeds for vehicles, and for people on foot and on a bicycle, are the engine's own estimates, not published figures, and are wide. Only the records are taken from sources: athletics and track cycling world records, and the Cannonball Run record for a car on motorways.".to_owned(),
			"A road that closed, a bridge that did not exist yet or a ferry crossing changes the route: the caller must measure the route as it was on the day.".to_owned(),
			"A journey made of several kinds of travel (run, then drive) is not modelled: pick the one kind that did most of it.".to_owned(),
			"Whether someone did make the journey is not decided here: only whether the time leaves room for it.".to_owned(),
		],
		formulas: vec![
			Formula::new("v = L / (T − delay)", "Average speed the journey needs, for a route of length L", wikipedia("Speed")),
			Formula::new("v_best = L·(1 − tolerance) / (T − delay)", "The same if the path was as much shorter as the tolerance allows", wikipedia("Speed")),
		],
	}
}

pub(crate) fn run(r: &Resolved, limits: &[String]) -> Result<Finding> {
	let length = r.v("route_length");
	let tolerance = r.v("route_length_tolerance");
	let total = r.v("time_available");
	let delay = r.v("departure_delay");
	let mode = r.v("mode") as usize;
	let road = r.v("road_type") as usize;
	if !(1..=5).contains(&mode) || !(1..=3).contains(&road) {
		return Err(EngineError::inconsistent(
			"the mode must be between 1 and 5 and the kind of road between 1 and 3",
		));
	}
	if total <= delay {
		return Err(EngineError::inconsistent(
			"the time before moving is as long as, or longer than, the time available",
		));
	}
	let moving = total - delay;
	let name = MODE_NAMES[mode - 1];
	let on = if mode >= 4 {
		format!(" on {}", ROAD_NAMES[road - 1])
	} else {
		String::new()
	};
	let required = length / moving;
	let s = speeds(mode, road, moving);
	let sp = spec();

	let mut b = FindingBuilder::new(InstrumentId::RouteTime, &sp.claim);
	// The most generous reading of the claim: the shortest path the tolerance allows, judged against
	// the fastest documented speed and not the most credible one.
	b.margin(
		Margin::new(
			&format!(
				"Average speed the route needs against the most that is credible for {name}{on}"
			),
			required,
			s.credible,
			Unit::MetrePerSecond,
		)
		.with_best_case(
			required * (1.0 - tolerance) * s.credible / s.record.max(1e-9),
			Unit::MetrePerSecond,
		),
	);
	b.fact(
		Fact::new(
			"required_speed",
			"Average speed the route needs",
			required,
			Unit::MetrePerSecond,
		)
		.between(required * (1.0 - tolerance), required),
	);
	b.fact(
		Fact::new(
			"typical_speed",
			"Typical average speed for this kind of traveller",
			s.typical.1,
			Unit::MetrePerSecond,
		)
		.between(s.typical.0, s.typical.2),
	);
	b.fact(Fact::new(
		"credible_speed",
		"The most an ordinary journey averages",
		s.credible,
		Unit::MetrePerSecond,
	));
	b.fact(Fact::new(
		"record_speed",
		"The fastest average documented (or estimated) for this kind of traveller over this time",
		s.record,
		Unit::MetrePerSecond,
	));
	b.fact(Fact::new(
		"share_of_typical",
		"Speed needed as a multiple of the typical speed",
		required / s.typical.1,
		Unit::Ratio,
	));
	b.fact(Fact::new(
		"moving_time",
		"Time left for moving",
		moving,
		Unit::Minute,
	));
	b.fact(Fact::new(
		"route_length",
		"Length of the route",
		length,
		Unit::Kilometre,
	));
	b.fact(Fact::new(
		"fastest_credible_time",
		"Shortest time an ordinary journey could take over this route",
		length / s.credible,
		Unit::Minute,
	));
	b.fact(Fact::new(
		"fastest_documented_time",
		"Shortest time at the fastest documented speed",
		length / s.record,
		Unit::Minute,
	));
	b.fact(Fact::new(
		"typical_time",
		"Time at the typical speed",
		length / s.typical.1,
		Unit::Minute,
	));

	b.assume(
		Some("route_length"),
		&format!(
			"The route is {} long, as measured by the caller along the roads or paths of the day, and the traveller followed it (a shorter path of up to {} less is allowed in the best case).",
			Unit::Kilometre.show(length),
			pct(tolerance)
		),
	);
	b.assume(
		Some("mode"),
		&format!(
			"{} averaging {} is typical{on}; the most an ordinary journey averages is {}; the fastest documented is {}.",
			capital(name),
			Unit::MetrePerSecond.show(s.typical.1),
			Unit::MetrePerSecond.show(s.credible),
			Unit::MetrePerSecond.show(s.record)
		),
	);
	b.assume(
		None,
		"The best case, used to decide between Breaks and Can't tell, takes the shortest path the tolerance allows and compares it with the fastest documented speed instead of the most credible one, by scaling the speed needed by the ratio of the two.",
	);
	b.assume(
		None,
		"The traveller moves at one steady average speed for all the time left for moving.",
	);

	b.difficulty(
		"The distance",
		"The longer the route, the more speed a fixed time demands: speed needed is distance divided by time.",
		(required / s.typical.1).clamp(0.1, 4.0),
	);
	b.difficulty(
		"Staying fast for that long",
		"A person or a vehicle cannot hold a top speed for a whole journey: stops, junctions, traffic and tiredness bring the average well below it.",
		(required / s.credible).clamp(0.1, 2.0),
	);
	b.difficulty(
		"Time lost before moving",
		"Time spent getting ready or waiting is taken off the time available, so the same distance has to be covered in less.",
		delay / total.max(1.0),
	);

	let summary = move |verdict: Verdict, _m: &[Margin]| {
		let base = format!(
			"The route is {} long and {} is left for moving, so it needs an average of {} ({} per hour). Typical for {name}{on} is {}",
			Unit::Kilometre.show(length),
			duration(moving),
			Unit::MetrePerSecond.show(required),
			sig4(required * 3.6) + " km",
			Unit::MetrePerSecond.show(s.typical.1),
		);
		match verdict {
			Verdict::Holds => {
				format!(
					"{base}, and the most an ordinary journey averages is {}: the route needs {} of that.",
					Unit::MetrePerSecond.show(s.credible),
					pct(required / s.credible)
				)
			}
			Verdict::Strained => {
				format!(
					"{base}, and the most an ordinary journey averages is {}: the route needs {} of that, so only the fastest of ordinary journeys would do it.",
					Unit::MetrePerSecond.show(s.credible),
					pct(required / s.credible)
				)
			}
			Verdict::CantTell => {
				format!(
					"{base}, and the most an ordinary journey averages is {}: this needs more than that, but not more than the fastest documented ({}), so it would take a record-level effort or an unusually fast journey, which the check cannot rule out.",
					Unit::MetrePerSecond.show(s.credible),
					Unit::MetrePerSecond.show(s.record)
				)
			}
			Verdict::Breaks => {
				format!(
					"{base}, and the fastest average documented for this kind of traveller over this time is {}: the route needs {} of that, even if the path was {} shorter than measured.",
					Unit::MetrePerSecond.show(s.record),
					pct(required / s.record),
					pct(tolerance)
				)
			}
		}
	};
	Ok(b.finish(summary, limits, r))
}

fn capital(s: &str) -> String {
	let mut c = s.chars();
	c.next().map_or_else(String::new, |f| {
		f.to_uppercase().collect::<String>() + c.as_str()
	})
}
