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
//! The margin compares the speed the claim requires with the most that is credible, which is the
//! engine's own estimate and decides only between *Holds*, *Strained* and *Can't tell*. A claim above
//! it is *Can't tell*: it needs a record-level effort or an unusually fast journey, which is unlikely
//! but has happened. Only a claim above a **ceiling** that a documented fact sets for this journey
//! (and above it even if the map's length is the lowest plausible) *Breaks*. The ceiling is:
//!
//! * for walking, running and cycling on a route that loses no more than 1 m of height per km (the
//!   World Athletics limit for a record course), the slowest world record set over a duration no
//!   longer than the time left for moving, plus [`RECORD_HEADROOM`]: someone who held a speed for
//!   the whole journey has averaged more over that record's time than anyone has, near enough (the
//!   record curve only falls with time). The records come from the record tables of `motion.travel`
//!   ([`crate::instruments::motion_travel::MODES`]), and only the rows that are records count, not the
//!   rows that table estimates. A walker uses the running records where no walking record is short
//!   enough;
//!   For a time shorter than any record, the shortest record bounds a route at least that record's
//!   distance long (with the shortest plausible path): the route's first stretch is a standing-start
//!   run of that distance, done in less than the record;
//! * for walking, running and cycling on a route that loses more height, or that is shorter in time
//!   and distance than any record, the fastest anyone has ridden a bicycle ([`FASTEST_BICYCLE`], paced behind a car):
//!   downhill a person can beat every record set on the flat, so the records do not bound them;
//! * for a car, van or lorry, the land speed record ([`LAND_SPEED_RECORD`]): no record of the
//!   fastest average over a journey of a given length exists for vehicles (the Cannonball Run
//!   record is an average over 25 hours on one route, and says nothing about a 20-minute drive), so
//!   only the fastest any wheeled vehicle has ever gone bounds them.
//!
//! The car and lorry speeds are therefore judged mostly by estimates, and a fast drive is nearly
//! always *Can't tell*, never *Breaks*, unless it is faster than any car has ever been.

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
use crate::instruments::motion_travel::RECORD_HEADROOM;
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

/// What sets the ceiling above which a claim breaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ceiling {
	/// The slowest world record over a duration no longer than the journey's, on a course that
	/// loses no more height than a record course may.
	Record,
	/// The fastest anyone has ridden a bicycle ([`FASTEST_BICYCLE`]).
	Bicycle,
	/// The land speed record ([`LAND_SPEED_RECORD`]).
	LandSpeed,
}

/// Speeds for one kind of traveller on one kind of road, m/s.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Speeds {
	/// The lowest, usual and highest typical average over a whole route (the engine's estimate).
	pub typical: (f64, f64, f64),
	/// The most an ordinary journey averages over a whole route (the engine's estimate).
	pub credible: f64,
	/// The speed no traveller of this kind has averaged over this time, from a documented fact.
	pub ceiling: f64,
	/// What sets `ceiling`.
	pub ceiling_kind: Ceiling,
}

/// The land speed record: `ThrustSSC`, driven by Andy Green, 1 227.986 km/h (763.035 mph), averaged
/// over two runs in opposite directions, Black Rock Desert, 15 October 1997. No wheeled vehicle has
/// gone faster, so none has averaged faster over a route. m/s.
pub const LAND_SPEED_RECORD: f64 = 1_227_986.0 / 3_600.0;

/// The fastest anyone has ridden a bicycle: Denise Mueller-Korenek, 296.009 km/h (183.932 mph),
/// paced behind a car, Bonneville Salt Flats, 16 September 2018. m/s.
pub const FASTEST_BICYCLE: f64 = 296_009.0 / 3_600.0;

/// The most height a course may lose per metre of its length and still count for a world record
/// (World Athletics Competition Rule 31.21.3: 1 in 1 000, 1 m per km).
pub const RECORD_COURSE_DROP: f64 = 0.001;

/// The rows of each people mode's table in [`MODES`] that are records, `[mode - 1]`: the walking
/// table's first, fourth and fifth rows and the cycling table's last row are that table's estimates.
const RECORD_ROWS: [core::ops::Range<usize>; 3] = [1..3, 0..10, 0..4];

/// A vehicle's average speeds on one kind of road, m/s: typical (low, likely, high), then credible.
type VehicleSpeeds = ((f64, f64, f64), f64);

/// Typical and credible average speeds for vehicles, `[mode - 4][road - 1]`, m/s. Every figure is
/// the engine's own estimate, widened, and says so in [`vehicle_source`].
const VEHICLES: [[VehicleSpeeds; 3]; 2] = [
	// A car or van.
	[
		((3.0, 5.5, 8.0), 14.0),
		((12.0, 17.0, 22.0), 27.0),
		((22.0, 27.0, 31.0), 33.0),
	],
	// A heavy lorry.
	[
		((2.5, 4.0, 6.0), 10.0),
		((10.0, 16.0, 20.0), 22.0),
		((18.0, 22.0, 25.0), 27.0),
	],
];

/// Typical and credible speeds of a person on foot or on a bicycle (road type does not matter),
/// `[mode - 1]`, m/s: the engine's estimates.
const PEOPLE: [((f64, f64, f64), f64); 3] = [
	((1.07, 1.34, 1.50), 2.0),
	((2.2, 2.8, 3.5), 4.5),
	((3.5, 5.0, 6.5), 9.0),
];

/// The ceiling a people mode's (1 to 3) records set for a journey of `duration` seconds over a
/// route at least `length` metres long, m/s, plus [`RECORD_HEADROOM`]:
///
/// * the slowest record set over a time no longer than `duration`: nobody has averaged more over
///   that record's time, and the record curve only falls with time;
/// * for a journey shorter than every record, the shortest record if the route is at least that
///   record's distance: the route's first stretch is a run of that distance from a standing start,
///   and it took less than the record. A route that long and that quick needs more than the
///   record's average speed, so the record bounds it;
/// * otherwise `None`.
///
/// Only records count, never the estimated rows of the table, and records are never interpolated
/// between.
fn record_ceiling(mode: usize, duration: f64, length: f64) -> Option<f64> {
	let rows = &MODES[mode - 1].ceiling[RECORD_ROWS[mode - 1].clone()];
	let slowest = rows
		.iter()
		.filter(|&&(t, _)| t <= duration)
		.map(|&(_, v)| v)
		.reduce(f64::min);
	let shortest = rows
		.iter()
		.min_by(|a, b| a.0.total_cmp(&b.0))
		.filter(|&&(t, v)| t * v <= length)
		.map(|&(_, v)| v);
	slowest.or(shortest).map(|v| v * RECORD_HEADROOM)
}

/// The speeds for a mode (1 to 3 people, 4 and 5 vehicles) on a road type (1 to 3) over a journey of
/// `duration` seconds on a route at least `length` metres long that loses `drop` metres of height
/// per metre of its length.
pub fn speeds(mode: usize, road: usize, duration: f64, length: f64, drop: f64) -> Speeds {
	if mode <= 3 {
		let (typical, credible) = PEOPLE[mode - 1];
		let record = (drop <= RECORD_COURSE_DROP)
			.then(|| {
				record_ceiling(mode, duration, length)
					// No walking record is that short: nobody walks faster than the running records.
					.or_else(|| {
						(mode == 1)
							.then(|| record_ceiling(2, duration, length))
							.flatten()
					})
			})
			.flatten();
		let (ceiling, ceiling_kind) = record.map_or((FASTEST_BICYCLE, Ceiling::Bicycle), |v| {
			(v, Ceiling::Record)
		});
		return Speeds {
			typical,
			credible: credible.min(ceiling),
			ceiling,
			ceiling_kind,
		};
	}
	let (typical, credible) = VEHICLES[mode - 4][road - 1];
	Speeds {
		typical,
		credible,
		ceiling: LAND_SPEED_RECORD,
		ceiling_kind: Ceiling::LandSpeed,
	}
}

/// What sets the ceiling, as a noun phrase.
fn ceiling_words(kind: Ceiling) -> &'static str {
	match kind {
		Ceiling::Record => {
			"a world record for this kind of traveller on a course that loses no more than 1 m of height per km, with 1% of headroom: the slowest set over as long as this or less or, for a journey quicker than every record, the shortest record, which the route's first stretch would have beaten"
		}
		Ceiling::Bicycle => {
			"the fastest anyone has ever ridden a bicycle (paced behind a car), which bounds a person whatever the slope, where no record does"
		}
		Ceiling::LandSpeed => {
			"the fastest any wheeled vehicle has ever gone (the land speed record)"
		}
	}
}

fn vehicle_source() -> Vec<Source> {
	vec![
		Source::new(
			"Land speed record: ThrustSSC, Andy Green, 1 227.986 km/h (763.035 mph), the mean of two runs, Black Rock Desert, 15 October 1997 (the ceiling for vehicles)",
			"https://en.wikipedia.org/wiki/Land_speed_record",
		),
		Source::note(
			"Typical and credible vehicle speeds are the engine's own estimates, not published figures, and are wide: typical averages over a whole route, and the most an ordinary journey averages (below the legal limit for the road, once stops are counted). They decide only between Holds, Strained and Can't tell",
		),
	]
}

fn people_source() -> Vec<Source> {
	vec![
		Source::new(
			"FHWA, Manual on Uniform Traffic Control Devices: pedestrian clearance timed at 3.5 ft/s (1.07 m/s), a slow walker's speed (cited through an FHWA operations report, not the manual itself); the typical figures here are the engine's estimate",
			"https://ops.fhwa.dot.gov/publications/fhwahop08024/chapter5.htm",
		),
		Source::note(
			"Typical and credible speeds of people on foot and on a bicycle are the engine's own estimates, widened; the ceilings are the world records in motion.travel",
		),
		Source::new(
			"World Athletics Competition Rule 31.21.3: a road record course may lose no more than 1 in 1 000 (1 m per km) between start and finish",
			"https://aims-worldrunning.org/world-records.html",
		),
		Source::new(
			"Denise Mueller-Korenek: 296.009 km/h (183.932 mph) on a bicycle paced behind a car, Bonneville Salt Flats, 16 September 2018 (the ceiling for people where no record bounds them)",
			"https://en.wikipedia.org/wiki/Denise_Mueller-Korenek",
		),
	]
}

pub(crate) fn spec() -> InstrumentSpec {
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
		question: "What average speed does it take to cover a route of this length in the time available, and how does that compare with what is typical, what an ordinary journey averages, and the fastest any traveller of this kind is documented to have gone?".to_owned(),
		claim: "A traveller of the stated kind could have covered the route in the time available, once any time lost before setting off is taken away.".to_owned(),
		inputs: vec![
			InputSpec::setting("route_length", "Length of the route", Unit::Kilometre, (1.0, 4.0e7), 10_000.0)
				.help("How long the route actually travelled is, measured along the roads or paths as they were on the day. A map service gives this; it is not the straight-line distance.")
				.source(Source::note("Supplied by the caller from a map; the engine does no geometry of its own")),
			InputSpec::quantity("route_length_tolerance", "How much shorter the real path could be", Unit::Fraction, (0.0, 0.5), (0.0, 0.02, 0.10))
				.help("The path actually taken may be shorter than the measured route: a corner cut, a straighter lane, a shortcut the map does not know. This is the most it could be shorter by, as a share of the length. The best case takes the top of the plausible range.")
				.source(Source::note("The engine's own allowance; map-measured route lengths are rarely wrong by more than a few percent, but a shortcut can be larger")),
			InputSpec::setting("time_available", "Time available", Unit::Minute, (1.0, 1.0e7), 1800.0)
				.help("How long the journey took, from the clock starting to arriving at the end."),
			InputSpec::quantity("departure_delay", "Time before moving", Unit::Second, (0.0, 1.0e6), (0.0, 0.0, 0.0))
				.help("Time at the start, or at stops, that is not spent moving: getting ready, loading, waiting for a signal. It is taken off the time available.")
				.source(Source::note("A choice by the person asking; zero means no time lost")),
			mode,
			InputSpec::setting("road_type", "Kind of road", Unit::Count, (1.0, 3.0), 3.0)
				.help("1 busy city streets, 2 ordinary roads outside cities, 3 motorways. It sets how fast a car or a lorry typically averages; walking, running and cycling are not affected by it.")
				.source(Source::note("The engine's own grouping of roads")),
			InputSpec::setting("height_lost", "How much lower the end is than the start", Unit::Metre, (-9_000.0, 9_000.0), 0.0)
				.help("The height of the start less the height of the end, from a map: positive if the route runs downhill overall. World records for walking, running and cycling count only on courses that lose no more than 1 m per km; on a route that loses more, a person can beat them, so the check does not hold them to the records.")
				.source(Source::note("Supplied by the caller from a map")),
		],
		limits: vec![
			"Speeds are averages over a whole route held for the whole time: acceleration, braking, junctions, traffic, hills, weather and fatigue are only in the ranges, not worked out.".to_owned(),
			"Typical and credible speeds are the engine's own estimates, not published figures, and are wide; they never decide a Breaks. Breaks needs a speed above a documented ceiling: a world record over the same time or less for people on a course that does not lose height, the fastest anyone has ridden a bicycle for people otherwise, and the land speed record for vehicles. A fast drive is therefore Can't tell, not Breaks, unless no car has ever gone that fast.".to_owned(),
			"For people the records are for one person moving under their own power, alone on a course that does not lose height; a strong tailwind on a straight route, or riding in the shelter of other riders, can come close to a record or pass it.".to_owned(),
			"A road that closed, a bridge that did not exist yet or a ferry crossing changes the route: the caller must measure the route as it was on the day.".to_owned(),
			"A journey made of several kinds of travel (run, then drive) is not modelled: pick the one kind that did most of it.".to_owned(),
			"Whether someone did make the journey is not decided here: only whether the time leaves room for it.".to_owned(),
			"Checked against real journeys only for runners and cyclists (an elite marathon and a long-distance ride); the vehicle speeds have not been checked against a real case.".to_owned(),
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
	let height_lost = r.v("height_lost");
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
	if height_lost.abs() > length {
		return Err(EngineError::inconsistent(
			"the route cannot rise or fall by more than its own length",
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
	let sp = spec();
	// The best case takes the shortest path the plausible range of the tolerance allows.
	let tolerance_best = sp
		.inputs
		.iter()
		.find(|i| i.key == "route_length_tolerance")
		.map_or(tolerance, |i| tolerance.max(i.plausible.high));
	let required_best = required * (1.0 - tolerance_best);
	let s = speeds(
		mode,
		road,
		moving,
		length * (1.0 - tolerance_best),
		height_lost / length,
	);

	let mut b = FindingBuilder::new(InstrumentId::RouteTime, &sp.claim);
	b.margin(
		Margin::new(
			&format!(
				"Average speed the route needs against the most an ordinary journey averages for {name}{on} (the engine's estimate)"
			),
			required,
			s.credible,
			Unit::MetrePerSecond,
		)
		.with_best_case(
			required_best * s.credible / s.ceiling.max(1e-9),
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
		.between(required_best, required),
	);
	b.fact(
		Fact::new(
			"typical_speed",
			"Typical average speed for this kind of traveller (the engine's estimate)",
			s.typical.1,
			Unit::MetrePerSecond,
		)
		.between(s.typical.0, s.typical.2),
	);
	b.fact(Fact::new(
		"credible_speed",
		"The most an ordinary journey averages (the engine's estimate)",
		s.credible,
		Unit::MetrePerSecond,
	));
	b.fact(Fact::new(
		"record_speed",
		"The documented ceiling: the speed above which the check calls the journey impossible",
		s.ceiling,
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
		"Shortest time at the documented ceiling",
		length / s.ceiling,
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
			pct(tolerance_best)
		),
	);
	b.assume(
		Some("mode"),
		&format!(
			"{} averaging {} is typical{on}, and the most an ordinary journey averages is {}: both are the engine's estimates. The ceiling, {}, is {}.",
			capital(name),
			Unit::MetrePerSecond.show(s.typical.1),
			Unit::MetrePerSecond.show(s.credible),
			Unit::MetrePerSecond.show(s.ceiling),
			ceiling_words(s.ceiling_kind)
		),
	);
	if mode <= 3 {
		b.assume(
			Some("height_lost"),
			&if s.ceiling_kind == Ceiling::Record {
				format!(
					"The route loses {} of height, no more than a record course may (1 m per km), so the world records bound it.",
					Unit::Metre.show(height_lost.max(0.0))
				)
			} else if height_lost / length > RECORD_COURSE_DROP {
				format!(
					"The route loses {} of height, more than a record course may (1 m per km), so the world records do not bound it.",
					Unit::Metre.show(height_lost)
				)
			} else {
				"No record is set over a time this short, so the world records do not bound it.".to_owned()
			},
		);
	}
	b.assume(
		None,
		"The best case, used to decide between Breaks and Can't tell, takes the shortest path the plausible tolerance allows and compares it with the documented ceiling instead of the engine's estimate of an ordinary journey, by scaling the speed needed by the ratio of the two.",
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
					"{base}, and the engine's estimate of the most an ordinary journey averages is {}: the route needs {} of that.",
					Unit::MetrePerSecond.show(s.credible),
					pct(required / s.credible)
				)
			}
			Verdict::Strained => {
				format!(
					"{base}, and the engine's estimate of the most an ordinary journey averages is {}: the route needs {} of that, so it needs one of the fastest ordinary journeys.",
					Unit::MetrePerSecond.show(s.credible),
					pct(required / s.credible)
				)
			}
			Verdict::CantTell => {
				format!(
					"{base}, and the engine's estimate of the most an ordinary journey averages is {}: this needs more than that, but less than the ceiling of {}, {}, so it would take an exceptional effort or an unusually fast journey, which the check cannot rule out.",
					Unit::MetrePerSecond.show(s.credible),
					Unit::MetrePerSecond.show(s.ceiling),
					ceiling_words(s.ceiling_kind)
				)
			}
			Verdict::Breaks => {
				format!(
					"{base}. {} is {}: even if the path was {} shorter than measured, the route needs {} of that.",
					capital(ceiling_words(s.ceiling_kind)),
					Unit::MetrePerSecond.show(s.ceiling),
					pct(tolerance_best),
					pct(required_best / s.ceiling)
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
