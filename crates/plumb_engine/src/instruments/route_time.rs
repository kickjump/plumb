//! Route averages, ordinary estimates, and speed limits for documented equipment.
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
use crate::instruments::wikipedia;
use crate::unit::Unit;
use crate::unit::duration;
use crate::unit::sig4;

/// Modes in input order.
pub const MODE_NAMES: [&str; 6] = [
	"a walker",
	"a runner",
	"a cyclist",
	"a car or van",
	"a heavy lorry",
	"a ship",
];
/// Road types in input order.
pub const ROAD_NAMES: [&str; 3] = [
	"busy city streets",
	"ordinary roads outside cities",
	"motorways",
];

type Typical = ((f64, f64, f64), f64);

const PEOPLE: [Typical; 3] = [
	((1.07, 1.34, 1.50), 2.0),
	((2.2, 2.8, 3.5), 4.5),
	((3.5, 5.0, 6.5), 9.0),
];
const VEHICLES: [[Typical; 3]; 2] = [
	[
		((3.0, 5.5, 8.0), 14.0),
		((12.0, 17.0, 22.0), 27.0),
		((22.0, 27.0, 31.0), 33.0),
	],
	[
		((2.5, 4.0, 6.0), 10.0),
		((10.0, 16.0, 20.0), 22.0),
		((18.0, 22.0, 25.0), 27.0),
	],
];

#[derive(Clone, Copy)]
struct SpeedEvidence {
	mode: usize,
	speed: f64,
	name: &'static str,
	url: &'static str,
}

// These apply only when the caller selects the equipment and its documented operating
// conditions. A category record measures what happened once, so it stays a benchmark.
const SPEED_EVIDENCE: [SpeedEvidence; 3] = [
	SpeedEvidence {
		mode: 4,
		speed: 305.0 / 3.6,
		name: "Porsche Taycan Turbo GT with Weissach package, factory top-speed specification",
		url: "https://newsroom.porsche.com/en_PME/2025/products/listicle-the-new-porsche-taycan-turbo-gt.html",
	},
	SpeedEvidence {
		mode: 5,
		speed: 90.0 / 3.6,
		name: "operative 90 km/h lorry speed limiter, Council Directive 92/6/EEC",
		url: "https://eur-lex.europa.eu/legal-content/en/TXT/?uri=CELEX:31992L0006",
	},
	SpeedEvidence {
		mode: 6,
		speed: 66.0 * 1_852.0 / 3_600.0,
		name: "Destriero under the stated 66-knot maximum operating speed, Fincantieri",
		url: "https://www.fincantieri.com/en/newsroom/press-releases/2017/25th-anniversary-of-the-destriero-challenge",
	},
];

const ATHLETICS_RULES: &str = "https://worldathletics.org/download/download?filename=0277615c-b22b-423f-8d44-2a93fc26854b.pdf&urlslug=C1.1%2B-%2BCompetition%2BRules";
const COURSE_DROP: f64 = 0.001;

fn benchmark(
	class: usize,
	mode: usize,
	length: f64,
	elapsed: f64,
	grade: f64,
) -> Option<(f64, Source)> {
	match (class, mode) {
		(1, 1) if grade <= COURSE_DROP && length == 20_000.0 => {
			Some((
				20_000.0 / 4_570.0,
				Source::new(
					"World Athletics, Yamanishi's 20 km race walk in 1:16:10",
					"https://worldathletics.org/en/competitions/world-athletics-championships/world-athletics-championships-tokyo-2025-7190593/news/report/yamanishi-breaks-world-20km-race-walk-record-in-kobe",
				),
			))
		}
		(2, 2) if grade <= COURSE_DROP && length == 100.0 => {
			Some((
				100.0 / 9.58,
				Source::new(
					"World Athletics, Bolt's standing-start 100 m in 9.58 s",
					"https://worldathletics.org/disciplines/sprint/100-metres",
				),
			))
		}
		(3, 2) if grade <= COURSE_DROP && length == 42_195.0 => {
			Some((
				42_195.0 / 7_170.0,
				Source::new(
					"World Athletics, Sawe's ratified marathon in 1:59:30",
					"https://worldathletics.org/news/press-releases/ratified-world-records-sawe-ehammer-charlton-mcrae-yan-duplantis-assefa",
				),
			))
		}
		(4, 3) if grade.abs() <= f64::EPSILON && elapsed == 3_600.0 => {
			Some((
				92_430.0 / 3_600.0,
				Source::new(
					"WHPVA, Russo's 92.43 km standing-start hour on a faired bicycle",
					"https://www.whpva.org/land.html",
				),
			))
		}
		_ => None,
	}
}

pub(crate) fn spec() -> InstrumentSpec {
	let mut evidence = InputSpec::setting("speed_evidence", "Documented vehicle and operating conditions", Unit::Count, (0.0, 3.0), 0.0)
		.help("0 unspecified, 1 stock Porsche Taycan Turbo GT with Weissach package under its rated conditions, 2 lorry with a functioning 90 km/h limit that applies throughout the route, 3 Destriero with a confirmed maximum of 66 knots over ground. Select only when the cited limit applies to the actual vehicle and conditions.");
	evidence
		.sources
		.extend(SPEED_EVIDENCE.map(|limit| Source::new(limit.name, limit.url)));
	InstrumentSpec {
		id: InstrumentId::RouteTime,
		title: "Could the route be covered in that time?".to_owned(),
		question: "How fast would the traveller have to average, and does that exceed a documented limit for this route?".to_owned(),
		claim: "A traveller of the stated kind could have covered the route in the time available, once any time lost before setting off is taken away.".to_owned(),
		inputs: vec![
			InputSpec::setting("route_length", "Length of the route", Unit::Kilometre, (1.0, 4.0e7), 10_000.0)
				.help("Length measured along the route, including turns."),
			InputSpec::quantity("route_length_tolerance", "How much shorter the real path could be", Unit::Fraction, (0.0, 0.5), (0.0, 0.02, 0.10))
				.help("Estimated shortcut or measurement allowance. The favourable path uses at least the plausible high allowance.")
				.source(Source::note("The engine's suggested allowance for map error and possible shortcuts")),
			InputSpec::setting("route_length_error_bound", "Maximum possible route shortening", Unit::Fraction, (-1.0, 0.5), -1.0)
				.help("−1 means the possible shortening is unknown. Zero fixes a certified distance. Otherwise give a documented upper bound on how much shorter this route could have been."),
			InputSpec::setting("time_available", "Time available", Unit::Minute, (1.0, 1.0e7), 1_800.0)
				.help("Elapsed time from the start of the journey window until arrival."),
			InputSpec::quantity("departure_delay", "Time before moving", Unit::Second, (0.0, 1.0e6), (0.0, 0.0, 0.0))
				.help("Time before starting or spent stopped.")
				.source(Source::note("Use the best available timing evidence. The default assumes no delay.")),
			InputSpec::setting("mode", "How the traveller moved", Unit::Count, (1.0, 6.0), 4.0)
				.help("1 walking, 2 running, 3 cycling, 4 car or van, 5 heavy lorry, 6 ship."),
			InputSpec::setting("road_type", "Kind of road", Unit::Count, (1.0, 3.0), 3.0)
				.help("1 city, 2 ordinary roads, 3 motorway. Used for car and lorry estimates."),
			InputSpec::setting("height_lost", "How much lower the end is than the start", Unit::Metre, (-9_000.0, 9_000.0), 0.0)
				.help("Net elevation change, positive downhill. It constrains the shortest possible path and record-course comparisons.")
				.source(Source::new("World Athletics, Competition Rule 31.21.3: road record courses may lose at most 1 m per km", ATHLETICS_RULES)),
			InputSpec::setting("record_class", "Comparable competition class", Unit::Count, (0.0, 4.0), 0.0)
				.help("0 unspecified, 1 certified 20 km race walk, 2 standing-start 100 m track sprint, 3 certified marathon, 4 faired bicycle standing-start hour on a closed track. Choose only when distance, starting conditions and equipment match. The record is a comparison, not a physical maximum."),
			evidence,
			InputSpec::setting("verified_speed_limit", "Verified top speed for this traveller and route", Unit::MetrePerSecond, (0.0, 1.0e6), 0.0)
				.help("Zero means unknown. Enter a documented upper bound on ground speed, including favourable slope, wind or current. Supply its source in your case. A speed law, performance record or ordinary average alone does not establish this bound."),
		],
		limits: vec![
			"Ordinary speeds are estimates. Records describe specific distances, equipment and conditions. A comparable record, when shown, is a benchmark.".to_owned(),
			"A claim can Break when a documented minimum distance still requires more than the verified speed limit for the traveller and conditions. Generic travel modes supply no physical top speed. The ordinary shortcut allowance supplies no minimum distance.".to_owned(),
			"The model has no route geometry beyond length and net elevation change. It cannot infer road closures, sharp turns, ocean conditions, wind, pacing or equipment from the mode alone.".to_owned(),
			"Observed runs, rides and a historical drive check that real journeys survive. The stock-vehicle, governed-lorry and ship limits have not been checked against real journeys with independently verified applicable bounds.".to_owned(),
		],
		formulas: vec![Formula::new("v = L / (T − delay)", "Average speed needed", wikipedia("Speed"))],
	}
}

pub(crate) fn run(r: &Resolved, limits: &[String]) -> Result<Finding> {
	let length = r.v("route_length");
	let height_lost = r.v("height_lost");
	let mode = r.v("mode") as usize;
	let road = r.v("road_type") as usize;
	let total = r.v("time_available");
	let delay = r.v("departure_delay");
	let fixed_tolerance = r.v("route_length_error_bound");
	let declared_limit = r.v("verified_speed_limit");
	let record_class = r.v("record_class") as usize;
	let evidence = (r.v("speed_evidence") as usize)
		.checked_sub(1)
		.map(|i| SPEED_EVIDENCE[i]);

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
	if fixed_tolerance < 0.0 && fixed_tolerance != -1.0 {
		return Err(EngineError::inconsistent(
			"use −1 for the ordinary route allowance or give a nonnegative bound",
		));
	}
	if evidence.is_some_and(|e| e.mode != mode || declared_limit > 0.0) {
		return Err(EngineError::inconsistent(
			"choose one documented limit for the actual mode of travel",
		));
	}

	let moving = total - delay;
	let has_distance_bound = fixed_tolerance >= 0.0;
	let tolerance = if has_distance_bound {
		fixed_tolerance
	} else {
		r.v("route_length_tolerance").max(0.10)
	};
	let shortest = (length * (1.0 - tolerance)).max(height_lost.abs());
	let minimum_distance = if has_distance_bound {
		shortest
	} else {
		height_lost.abs()
	};
	let grade = height_lost / shortest;
	let required = length / moving;
	let favourable = shortest / moving;
	let typical = match mode {
		1..=3 => Some(PEOPLE[mode - 1]),
		4..=5 => Some(VEHICLES[mode - 4][road - 1]),
		_ => None,
	};
	let speed_limit = evidence.map(|e| (e.speed, e.name)).or_else(|| {
		(declared_limit > 0.0).then_some((
			declared_limit,
			"the verified speed bound provided for this traveller and route",
		))
	});
	let mut b = FindingBuilder::new(InstrumentId::RouteTime, &spec().claim);
	let short_route_label = if has_distance_bound {
		"Shortest allowed route"
	} else {
		"Favourable route length estimate"
	};

	for (key, label, value, unit) in [
		(
			"route_length",
			"Measured route length",
			length,
			Unit::Kilometre,
		),
		(
			"shortest_route_length",
			short_route_label,
			shortest,
			Unit::Kilometre,
		),
		(
			"favourable_course_grade",
			"Net fall per metre on the shortest route",
			grade,
			Unit::Ratio,
		),
		("moving_time", "Time left for moving", moving, Unit::Minute),
	] {
		b.fact(Fact::new(key, label, value, unit));
	}
	b.fact(
		Fact::new(
			"required_speed",
			"Average speed the route needs",
			required,
			Unit::MetrePerSecond,
		)
		.between(favourable, required),
	);

	if let Some(((low, usual, high), credible)) = typical {
		b.margin(
			Margin::new(
				"Speed needed against the ordinary journey estimate",
				required,
				credible,
				Unit::MetrePerSecond,
			)
			.as_estimate(),
		);
		b.fact(
			Fact::new(
				"typical_speed",
				"Typical average speed estimate",
				usual,
				Unit::MetrePerSecond,
			)
			.between(low, high),
		);
		b.fact(Fact::new(
			"credible_speed",
			"Upper ordinary average speed estimate",
			credible,
			Unit::MetrePerSecond,
		));
		b.fact(Fact::new(
			"share_of_typical",
			"Speed needed as a multiple of the typical speed",
			required / usual,
			Unit::Ratio,
		));
		b.fact(Fact::new(
			"fastest_credible_time",
			"Time at the upper ordinary speed estimate",
			length / credible,
			Unit::Minute,
		));
		b.fact(Fact::new(
			"typical_time",
			"Time at the typical speed estimate",
			length / usual,
			Unit::Minute,
		));
	}
	if let Some((speed, name)) = speed_limit {
		if minimum_distance > 0.0 {
			b.margin(Margin::new(
				"Minimum distance's average speed against the documented limit",
				minimum_distance / moving,
				speed,
				Unit::MetrePerSecond,
			));
			b.fact(Fact::new(
				"fastest_documented_time",
				"Minimum time under the documented speed limit",
				minimum_distance / speed,
				Unit::Minute,
			));
		}
		if !has_distance_bound {
			b.margin(
				Margin::new(
					"Favourable route estimate against the documented speed limit",
					favourable,
					speed,
					Unit::MetrePerSecond,
				)
				.as_estimate(),
			);
		}
		b.fact(Fact::new("speed_limit", name, speed, Unit::MetrePerSecond));
	} else if let Some((speed, source)) = benchmark(record_class, mode, length, moving, grade) {
		b.fact(Fact::new(
			"record_speed",
			&source.label,
			speed,
			Unit::MetrePerSecond,
		));
		b.assume(
			Some("mode"),
			&format!(
				"Comparable performance benchmark: {} ({}).",
				source.label,
				source.url.as_deref().unwrap_or_default()
			),
		);
	}
	if let Some(e) = evidence {
		b.assume(
			Some("speed_evidence"),
			&format!(
				"The reported equipment and conditions fit {} ({}).",
				e.name, e.url
			),
		);
	}
	b.difficulty(
		"Distance and moving time",
		"A shorter time calls for a faster average.",
		1.0,
	);

	let name = MODE_NAMES[mode - 1];
	let summary = move |verdict, _: &[Margin]| {
		let base = format!(
			"For {name}, {} in {} of moving time needs an average of {} ({} km/h). The {} needs {}.",
			Unit::Kilometre.show(length),
			duration(moving),
			Unit::MetrePerSecond.show(required),
			sig4(required * 3.6),
			if has_distance_bound {
				"shortest allowed route"
			} else {
				"estimated shorter route"
			},
			Unit::MetrePerSecond.show(favourable)
		);
		if let Some((speed, limit_name)) = speed_limit {
			let detail = match (verdict, has_distance_bound) {
				(Verdict::Breaks, true) => "The shortest allowed route exceeds it.",
				(Verdict::Breaks, false) => {
					"The elevation change alone requires more speed than that."
				}
				(Verdict::CantTell, true) => {
					"The shortest allowed route fits that limit. The ordinary journey estimate leaves the claim uncertain."
				}
				(_, true) => "The shortest allowed route fits that limit.",
				(_, false) => {
					"The possible shortcut is unknown. The shorter route uses an estimated distance."
				}
			};
			return format!(
				"{base} The speed limit is {} for {limit_name}. {detail}",
				Unit::MetrePerSecond.show(speed)
			);
		}
		match typical {
			Some((_, credible)) => {
				format!(
					"{base} The estimated upper end for an ordinary journey is {}. {}",
					Unit::MetrePerSecond.show(credible),
					if verdict == Verdict::CantTell {
						"The nominal route exceeds that estimate. Its physical speed limit is unknown."
					} else {
						"The nominal route fits the estimate."
					}
				)
			}
			None => format!("{base} The ship's physical speed limit is unknown."),
		}
	};
	Ok(b.finish(summary, limits, r))
}
