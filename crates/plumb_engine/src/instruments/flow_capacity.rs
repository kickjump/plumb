//! `flow.capacity`: how many vehicles, or how many people on foot, can pass a road, a gate or an
//! exit in a given time?
//!
//! # Vehicles on a road
//!
//! A lane has a **capacity**: the most vehicles per hour it can pass. The Highway Capacity Manual
//! (HCM, Transportation Research Board) gives 2 400 passenger cars per hour per lane as the most
//! for a basic freeway lane (2 250 to 2 400, by free-flow speed) and 1 700 per hour in one direction
//! of a two-lane road. A signalised city lane passes up to 1 900 cars per hour of green light, which
//! is roughly 800 to 1 000 per hour once the red light's share is counted.
//!
//! When demand beats capacity a queue forms, and then the lane passes **less** than before: the
//! queue discharge rate is lower than the flow before breakdown (the *capacity drop*). The HCM puts
//! the discharge at 2 000 to 2 300 cars per hour per lane on a freeway and works its examples with
//! a 7% drop. The instrument takes the drop off the capacity when a queue has formed.
//!
//! # People on foot
//!
//! Through a door, gate or corridor the **specific flow** (people per second per metre of width)
//! depends on how crowded it is (the hydraulic model of the SFPE Handbook of Fire Protection
//! Engineering, ch. 59; Nelson and Mowrer): speed falls with density, `S = k·(1 − a·D)`, with
//! `a = 0.266` m² per person and `k` the speed of free walking, so the flow per metre is
//! `F = S·D = k·D·(1 − a·D)`. It peaks at `D = 1/(2a)`, about 1.9 people per square metre, at
//! `k/(4a)`, about 1.3 people per second per metre of width for a level surface, and falls
//! away on either side: a crowd denser than that moves *slower*, and at `1/a`, about 3.8 per square
//! metre, it stops. Only the effective width counts: a boundary layer along each wall, about 0.15 m
//! at a door, is not used.
//!
//! # The verdict
//!
//! Capacity estimates describe typical flow. A documented headway or count limit can rule it out.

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
use crate::unit::Unit;
use crate::unit::duration;
use crate::unit::pct;
use crate::unit::sig4;

/// The slope of the fall of walking speed with crowd density, m² per person (SFPE).
pub const SPEED_DENSITY_SLOPE: f64 = 0.266;

const HCM: &str = "https://nap.nationalacademies.org/resource/26432/Highway_Capacity_Manual_Edition_7.1_Chapters.pdf";

/// Flow of people through one metre of effective width at crowd density `density` (per square
/// metre) for free walking speed `k` (m/s): `k·D·(1 − a·D)`, zero at and beyond the jam density.
/// People per second per metre.
pub fn specific_flow(density: f64, k: f64) -> f64 {
	(k * density * (1.0 - SPEED_DENSITY_SLOPE * density)).max(0.0)
}

/// The density at which the flow per metre is greatest, per square metre: `1/(2a)`.
pub fn peak_density() -> f64 {
	1.0 / (2.0 * SPEED_DENSITY_SLOPE)
}

/// The density at which a crowd stops moving, per square metre: `1/a`.
pub fn jam_density() -> f64 {
	1.0 / SPEED_DENSITY_SLOPE
}

pub(crate) fn spec() -> InstrumentSpec {
	let passage_limit = InputSpec::setting("verified_passage_limit", "Documented maximum count in the time available", Unit::Count, (-1.0, 1.0e9), -1.0)
		.help("−1 means unknown. Use a documented maximum for the actual opening or road in this interval, allowing favourable conditions. Zero describes a closed opening.");
	let hcm = || {
		Source::new(
			"Highway Capacity Manual 7th ed. (Transportation Research Board): freeway lane capacity 2 250 to 2 400 passenger cars per hour per lane, two-lane highway 1 700 per hour per direction, queue discharge 2 000 to 2 300 per lane, 7% capacity drop in its examples (read through search summaries of the manual and agency guides, not in the manual itself)",
			HCM,
		)
	};
	let sfpe = || {
		Source::new(
			"SFPE Handbook of Fire Protection Engineering, 5th ed., ch. 59 (Nelson & Mowrer, the hydraulic model): S = k − a·k·D with a = 0.266 m²/person, maximum specific flow about 1.3 persons/s/m at 1.9 persons/m², boundary layers of 0.09 to 0.46 m (read through a search summary and a software manual, not the handbook)",
			"https://www.thunderheadeng.com/docs/2026-2/pathfinder/appendices/technical-reference/sfpe/",
		)
	};
	InstrumentSpec {
		id: InstrumentId::FlowCapacity,
		title: "How many could get through?".to_owned(),
		question: "How many vehicles, or how many people on foot, can pass a road, a gate or an exit in the time available, and could the number claimed have got out that way?".to_owned(),
		claim: "The number claimed could have passed the road or exit in the time available.".to_owned(),
		inputs: vec![
			InputSpec::setting("kind", "Vehicles or people", Unit::Count, (1.0, 2.0), 1.0)
				.help("1 for vehicles on a road, 2 for people on foot through a gate, exit or corridor."),
			InputSpec::setting("count", "How many passed", Unit::Count, (1.0, 1.0e9), 3_000.0)
				.help("The number of vehicles, or of people, said to have passed in the time available."),
			InputSpec::setting("time_available", "Time available", Unit::Minute, (1.0, 1.0e7), 3600.0)
				.help("How long they had, from the first passing to the last."),
			InputSpec::setting("minimum_headway", "Documented minimum time between consecutive passages in a lane", Unit::Second, (0.0, 1.0e7), 0.0)
				.help("Vehicles only. Zero means unknown. Enter a documented minimum gap that applies throughout this count, even under favourable conditions. The count includes a passage at either end of the measured interval."),
			passage_limit,
			InputSpec::setting("lanes", "Number of lanes (vehicles)", Unit::Count, (1.0, 40.0), 2.0)
				.help("How many lanes carry traffic the same way. Only used for vehicles."),
			InputSpec::quantity("lane_capacity", "Vehicles one lane can pass (vehicles)", Unit::PerHour, (0.0, 1.0), (1_700.0 / 3600.0, 2_300.0 / 3600.0, 2_400.0 / 3600.0))
				.help("Estimated vehicles one lane can pass in an hour without a queue. Design figures reported for freeways and two-lane roads are unchecked against the manual. The city estimate also allows for red lights. Only used for vehicles.")
				.source(hcm())
				.source(Source::note("The city figure is the engine's own estimate from the 1 900 per hour of green and a green share of 40 to 55%")),
			InputSpec::setting("queue", "A queue has formed (vehicles)", Unit::Flag, (0.0, 1.0), 0.0)
				.help("1 if cars were queuing at the narrowest point, 0 if traffic ran freely. A queue makes the lane pass less than it did before the queue formed. Only used for vehicles."),
			InputSpec::quantity("capacity_drop", "How much a queue cuts the flow (vehicles)", Unit::Fraction, (0.0, 0.5), (0.03, 0.07, 0.15))
				.help("The share of a lane's capacity lost once a queue forms (the capacity drop). Only used for vehicles, and only if a queue has formed.")
				.source(hcm())
				.source(Source::note("The 3% and 15% ends are the engine's own widening of the manual's 7%: published drops differ between sites and have not been checked against the studies")),
			InputSpec::setting("width", "Width of the gate or exit (people)", Unit::Metre, (0.3, 100.0), 3.0)
				.help("The clear width people pass through, wall to wall. Only used for people."),
			InputSpec::quantity("crowd_density", "How crowded it is (people)", Unit::PerSquareMetre, (0.05, 10.0), (1.0, 1.9, 3.0))
				.help("People per square metre in the crowd at the exit. Flow is greatest at about 1.9; the handbook estimate declines to zero at about 3.8. Its dense-crowd predictions are unchecked. Only used for people.")
				.source(sfpe()),
			InputSpec::quantity("free_walking_speed", "Walking speed with no crowd (people)", Unit::MetrePerSecond, (0.2, 3.0), (1.1, 1.38, 1.5))
				.help("How fast people walk when nothing slows them (k in the model). Only used for people.")
				.source(sfpe())
				.source(Source::note("The likely value is worked out from the published figures: the peak flow of 1.3 persons/s/m equals k/(4a) with a = 0.266, which gives k = 1.38 m/s; the ends are the engine's estimate for slow and quick crowds")),
			InputSpec::quantity("edge_layer", "Unused width along each wall (people)", Unit::Metre, (0.0, 1.0), (0.09, 0.15, 0.30))
				.help("People keep clear of walls and door frames; the width within this distance of each side is not used. Only used for people.")
				.source(sfpe()),
		],
		limits: vec![
			"Capacity figures are for ordinary conditions: weather, road works, crashes, heavy vehicles, junctions, signals and drivers' habits all change them, so a result near the edge says little.".to_owned(),
			"A queue is a yes or a no: how long it was, and how the flow changed as it formed and cleared, is not modelled. Nor is a bottleneck further along that the road could not clear.".to_owned(),
			"For people the model is steady flow of a single crowd of ordinary adults through a level opening; stairs, ramps, children, people with limited mobility, panic and crowd crushes are not modelled, and a crowd near the stopping density is not safe even where it moves.".to_owned(),
			"Vehicles are counted as ordinary cars; heavy vehicles, buses and motorbikes change the capacity.".to_owned(),
			"The design figures estimate typical flow. A documented minimum headway or passage limit for the actual site can establish a maximum count, even where there is no design estimate.".to_owned(),
			"The handbook design figures for vehicles and pedestrians have been read through secondary sources and remain unchecked against the handbooks.".to_owned(),
			"Compared with measured freeway evacuation and experimental doorway flows. The documented passage-limit comparison has not been checked against a real site with an independently established hard limit.".to_owned(),
		],
		formulas: vec![
			Formula::new("capacity = lanes × lane capacity × (1 − drop if a queue has formed)", "Vehicles per hour a road passes", Source::new("Highway Capacity Manual, 7th ed.", HCM)),
			Formula::new("F = k·D·(1 − a·D);  peak k/(4a) at D = 1/(2a);  jam at D = 1/a", "People per second per metre of width at crowd density D", sfpe()),
			Formula::new("flow = F × (width − 2 × edge layer)", "People per second through an opening", sfpe()),
		],
	}
}

pub(crate) fn run(r: &Resolved, limits: &[String]) -> Result<Finding> {
	let kind = r.v("kind") as usize;
	let count = r.v("count");
	let time = r.v("time_available");
	if !(1..=2).contains(&kind) {
		return Err(EngineError::inconsistent(
			"the kind must be 1 (vehicles) or 2 (people on foot)",
		));
	}
	let headway = r.v("minimum_headway");
	let total_limit = r.v("verified_passage_limit");
	if r.was_rounded("verified_passage_limit") {
		return Err(EngineError::inconsistent(
			"choose −1 for an unknown passage limit or enter a whole nonnegative count",
		));
	}
	if kind == 2 && headway > 0.0 {
		return Err(EngineError::inconsistent(
			"lane headway applies only to vehicles",
		));
	}
	let headway_limit = (headway > 0.0).then(|| {
		// Each lane can contribute a passage at the start, then one per full headway.
		let gaps = time / headway;
		(r.v("lanes") * (1.0 + (gaps + 4.0 * f64::EPSILON * gaps).floor())).min(1e9)
	});
	let passage_limit = match (total_limit >= 0.0, headway_limit) {
		(true, Some(limit)) => Some(total_limit.min(limit)),
		(true, None) => Some(total_limit),
		(false, limit) => limit,
	};
	let required = count / time;
	let r_density = r.v("crowd_density");
	let sp = spec();
	let input = |key: &str| sp.inputs.iter().find(|i| i.key == key);
	let mut b = FindingBuilder::new(InstrumentId::FlowCapacity, &sp.claim);

	// Capacity, the best it could be, and the words for what is being counted.
	let (available, best_available, per, who) = if kind == 1 {
		let lanes = r.v("lanes");
		let cap = r.v("lane_capacity");
		let queue = r.v("queue") >= 0.5;
		let drop = r.v("capacity_drop");
		let drop_low = input("capacity_drop").map_or(drop, |i| drop.min(i.plausible.low));
		let factor = if queue { 1.0 - drop } else { 1.0 };
		let best_factor = if queue { 1.0 - drop_low } else { 1.0 };
		let available = lanes * cap * factor;
		let best =
			lanes * input("lane_capacity").map_or(cap, |i| cap.max(i.plausible.high)) * best_factor;
		b.fact(Fact::new(
			"capacity_per_lane",
			"Vehicles one lane can pass",
			cap * factor,
			Unit::PerHour,
		));
		b.fact(Fact::new(
			"queue_drop_applied",
			"Share of the capacity lost to a queue",
			1.0 - factor,
			Unit::Fraction,
		));
		b.assume(
			Some("lane_capacity"),
			&format!(
				"Each of the {} lane{} passes {} with no queue.",
				sig4(lanes),
				if lanes == 1.0 { "" } else { "s" },
				Unit::PerHour.show(cap)
			),
		);
		b.assume(
			Some("queue"),
			&if queue {
				format!(
					"A queue formed, so each lane passes {} less than its free-flowing capacity.",
					pct(drop)
				)
			} else {
				"No queue formed: traffic ran freely at the lane's capacity.".to_owned()
			},
		);
		(available, best, Unit::PerHour, "vehicles")
	} else {
		let (width, density) = (r.v("width"), r.v("crowd_density"));
		let k = r.v("free_walking_speed");
		let edge = r.v("edge_layer");
		let edge_lo = input("edge_layer").map_or(edge, |i| edge.min(i.plausible.low));
		let effective = (width - 2.0 * edge).max(0.0);
		// The handbook's straight line reaches zero at the jam density and says nothing about how a
		// denser crowd moves, so there is no usual reading to judge there.
		let flow_per_metre = if density < jam_density() {
			specific_flow(density, k)
		} else {
			f64::NAN
		};
		let available = flow_per_metre * effective;
		let speed_high = input("free_walking_speed").map_or(k, |i| k.max(i.plausible.high));
		let best = speed_high / (4.0 * SPEED_DENSITY_SLOPE) * (width - 2.0 * edge_lo).max(0.0);
		b.fact(Fact::new(
			"effective_width",
			"Width actually used",
			effective,
			Unit::Metre,
		));
		b.fact(Fact::new(
			"specific_flow",
			"People per second through each metre of width at this crowd density",
			flow_per_metre,
			Unit::PerSecondPerMetre,
		));
		b.fact(Fact::new(
			"peak_specific_flow",
			"Most people per second through each metre of width, at the best crowd density",
			k / (4.0 * SPEED_DENSITY_SLOPE),
			Unit::PerSecondPerMetre,
		));
		b.fact(Fact::new(
			"density_at_peak_flow",
			"Crowd density at which the flow is greatest",
			peak_density(),
			Unit::PerSquareMetre,
		));
		b.fact(Fact::new(
			"jam_density",
			"Density at which the handbook fit reaches zero",
			jam_density(),
			Unit::PerSquareMetre,
		));
		b.assume(
			Some("crowd_density"),
			&format!(
				"The crowd at the opening is {} people per square metre; the flow is greatest at {} and the handbook fit stops at {}.",
				sig4(density),
				sig4(peak_density()),
				sig4(jam_density())
			),
		);
		b.assume(
			Some("edge_layer"),
			&format!(
				"{} along each wall is not used, leaving {} of the {} width.",
				Unit::Metre.show(edge),
				Unit::Metre.show(effective),
				Unit::Metre.show(width)
			),
		);
		(available, best, Unit::PerMinute, "people")
	};

	b.margin(
		Margin::new(
			"Required rate against the design estimate",
			required,
			available,
			per,
		)
		.as_estimate(),
	);
	if let Some(limit) = passage_limit {
		b.margin(Margin::new(
			"Claimed count against the documented maximum count",
			count,
			limit,
			Unit::Count,
		));
		b.fact(Fact::new(
			"maximum_passage_count",
			"Maximum count under the documented constraint",
			limit,
			Unit::Count,
		));
	}
	let beyond_line = kind == 2 && !available.is_finite();
	let most = available * time;
	b.fact(Fact::new(
		"required_rate",
		"Rate the claim needs",
		required,
		per,
	));
	b.fact(Fact::new(
		"capacity_rate",
		"Design estimate at the stated crowding or queue",
		available,
		per,
	));
	b.fact(Fact::new(
		"best_capacity_rate",
		"Favourable estimate of flow",
		best_available,
		per,
	));
	b.fact(Fact::new(
		"most_that_could_pass",
		"Estimated count at the design rate",
		most,
		Unit::Count,
	));
	b.fact(Fact::new(
		"time_needed",
		"Estimated time at the design rate",
		if available > 0.0 {
			count / available
		} else {
			f64::NAN
		},
		Unit::Minute,
	));
	b.fact(Fact::new(
		"best_time_needed",
		"Estimated time at the favourable design rate",
		count / best_available,
		Unit::Minute,
	));
	b.assume(
		None,
		"The flow is steady for the whole time available, with nothing further along holding it up.",
	);

	b.difficulty(
		"The number",
		"The more that has to pass, the more time or width it takes: flow is count divided by time.",
		(required / available.max(1e-12)).clamp(0.1, 3.0),
	);
	if kind == 1 {
		b.difficulty(
			"Queues cut the flow",
			"Once a queue forms the road passes fewer vehicles than before it formed, so a jam makes the same time even harder.",
			r.v("capacity_drop") * 5.0 * r.v("queue"),
		);
	} else {
		b.difficulty(
			"Crowding slows a crowd",
			"People walk slower the closer they are packed, so the flow is greatest at a moderate crowd and falls as it gets denser; a very dense crowd stops.",
			(r.v("crowd_density") / jam_density()).clamp(0.0, 1.0),
		);
	}

	let summary = move |verdict, _: &[Margin]| {
		let base = format!(
			"{} {who} in {} needs {}.",
			sig4(count),
			duration(time),
			per.show(required)
		);
		if let Some(limit) = passage_limit.filter(|_| verdict == Verdict::Breaks) {
			return format!(
				"{base} The documented passage constraint allows at most {} in that interval.",
				sig4(limit)
			);
		}
		if beyond_line {
			return format!(
				"{base} At {} people per square metre the handbook's flow estimate is outside its usable range.",
				sig4(r_density)
			);
		}
		let basis = format!(" The design estimate is {}.", per.show(available));
		match verdict {
			Verdict::Holds => format!("{base}{basis} The reported rate fits the estimate."),
			Verdict::Strained => format!("{base}{basis} The comparison is close to its limit."),
			_ => {
				format!(
					"{base}{basis} The design estimate cannot establish whether this rate was possible."
				)
			}
		}
	};
	Ok(b.finish(summary, limits, r))
}
