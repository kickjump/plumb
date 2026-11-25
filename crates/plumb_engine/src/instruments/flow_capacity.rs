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
//! The margin compares what the claim needs per second with what the road or exit can pass at the
//! values given. The best case (used to decide between Breaks and Can't tell) does not rest on the
//! published capacities, because they are design figures, read through summaries and not in the
//! manuals themselves, and measured flows can exceed them:
//!
//! * for vehicles it takes [`LANE_FLOW_CEILING`], one vehicle a second in every lane, and the
//!   smallest plausible queue drop;
//! * for people it takes [`PEOPLE_FLOW_CEILING`], half as much again as the handbook's peak flow
//!   per metre, whatever the crowd density, and the thinnest plausible unused edge.
//!
//! So a claim Breaks only when it needs more than those generous ceilings. A crowd at or above the
//! density where the handbook's straight line reaches zero ([`jam_density`]) is outside what the line
//! describes, and the check says Can't tell rather than judging a flow of zero.
//!
//! The pedestrian half has not been checked against a real, measured evacuation.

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

/// The most vehicles a lane is taken to pass in the best case, per second: one a second, 3 600 an
/// hour, half as much again as the manual's 2 400 for the best freeway lane. The engine's own bound,
/// not a published figure: the manual's capacities are for design and were not read at the source.
pub const LANE_FLOW_CEILING: f64 = 1.0;

/// The most people a metre of effective width is taken to pass in the best case, per second: half as
/// much again as the handbook's peak of about 1.3. The engine's own bound, not a published figure.
pub const PEOPLE_FLOW_CEILING: f64 = 2.0;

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
			InputSpec::setting("lanes", "Number of lanes (vehicles)", Unit::Count, (1.0, 40.0), 2.0)
				.help("How many lanes carry traffic the same way. Only used for vehicles."),
			InputSpec::quantity("lane_capacity", "Vehicles one lane can pass (vehicles)", Unit::PerHour, (0.0, 1.0), (1_700.0 / 3600.0, 2_300.0 / 3600.0, 2_400.0 / 3600.0))
				.help("The most vehicles one lane passes in an hour with no queue. Published figures: 2 400 for a freeway lane at best, 1 700 for one direction of a two-lane road, and for a lane in a city about 900 once the red light's share of each cycle is counted (a signalised lane passes up to 1 900 per hour of green). Only used for vehicles.")
				.source(hcm())
				.source(Source::note("The city figure is the engine's own estimate from the 1 900 per hour of green and a green share of 40 to 55%"))
				.source(Source::note("The best case does not use this range: it takes one vehicle a second per lane (3 600 an hour), because the manual's figures are for design and were not read at the source")),
			InputSpec::setting("queue", "A queue has formed (vehicles)", Unit::Flag, (0.0, 1.0), 0.0)
				.help("1 if cars were queuing at the narrowest point, 0 if traffic ran freely. A queue makes the lane pass less than it did before the queue formed. Only used for vehicles."),
			InputSpec::quantity("capacity_drop", "How much a queue cuts the flow (vehicles)", Unit::Fraction, (0.0, 0.5), (0.03, 0.07, 0.15))
				.help("The share of a lane's capacity lost once a queue forms (the capacity drop). Only used for vehicles, and only if a queue has formed.")
				.source(hcm())
				.source(Source::note("The 3% and 15% ends are the engine's own widening of the manual's 7%: published drops differ between sites and have not been checked against the studies")),
			InputSpec::setting("width", "Width of the gate or exit (people)", Unit::Metre, (0.3, 100.0), 3.0)
				.help("The clear width people pass through, wall to wall. Only used for people."),
			InputSpec::quantity("crowd_density", "How crowded it is (people)", Unit::PerSquareMetre, (0.05, 10.0), (1.0, 1.9, 3.0))
				.help("People per square metre in the crowd at the exit. Flow is greatest at about 1.9; a denser crowd moves slower, and at about 3.8 it stops. Only used for people.")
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
			"The figures are published for design, not measured on the day: they are read through search summaries and not checked against the manuals themselves. So the best case, which alone can make a claim Break, uses the engine's own wider ceilings: one vehicle a second per lane, and 2 people a second per metre of width.".to_owned(),
			"The pedestrian half has not been checked against a real, measured evacuation; the vehicle half only against one lane's measured flow in a hurricane evacuation.".to_owned(),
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
		let best = lanes * cap.max(LANE_FLOW_CEILING) * best_factor;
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
		let best = PEOPLE_FLOW_CEILING.max(k / (4.0 * SPEED_DENSITY_SLOPE))
			* (width - 2.0 * edge_lo).max(0.0);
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
			"Crowd density at which the crowd stops moving",
			jam_density(),
			Unit::PerSquareMetre,
		));
		b.assume(
			Some("crowd_density"),
			&format!(
				"The crowd at the opening is {} people per square metre; the flow is greatest at {} and the crowd stops at {}.",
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

	let margin = Margin::new(
		&format!(
			"{} that must pass in the time available against the most the road or opening can pass",
			capital(who)
		),
		required,
		available,
		per,
	);
	b.margin(if best_available > 0.0 && available.is_finite() {
		margin.with_best_case(required * available / best_available, per)
	} else {
		margin
	});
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
		"Most that can pass, at this crowding or queue",
		available,
		per,
	));
	b.fact(Fact::new(
		"best_capacity_rate",
		"Most that could pass in the best case",
		best_available,
		per,
	));
	b.fact(Fact::new(
		"most_that_could_pass",
		"The most that could pass in the time available",
		most,
		Unit::Count,
	));
	b.fact(Fact::new(
		"time_needed",
		"Shortest time the number claimed would take",
		if available > 0.0 {
			count / available
		} else {
			f64::NAN
		},
		Unit::Minute,
	));
	b.fact(Fact::new(
		"best_time_needed",
		"Shortest time the number claimed would take in the best case",
		count / best_available,
		Unit::Minute,
	));
	b.assume(
		None,
		"The best case, used to decide between Breaks and Can't tell, does not rest on the published capacities: it takes one vehicle a second per lane and the smallest plausible queue drop, or 2 people a second per metre of width at any crowd density and the thinnest plausible unused edge, and scales what is needed by the ratio.",
	);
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

	let summary = move |verdict: Verdict, _m: &[Margin]| {
		let opening = if kind == 1 { "road" } else { "opening" };
		if beyond_line {
			return format!(
				"{} {who} in {} is {}. A crowd of {} people per square metre is at or past the density where the handbook's model of crowd flow stops ({}), so the model cannot say how fast it moves and the check cannot tell; in the best case, at any density, the opening could pass {}, so the number claimed would take at least {}.",
				sig4(count),
				duration(time),
				per.show(required),
				sig4(r_density),
				sig4(jam_density()),
				per.show(best_available),
				duration(count / best_available),
			);
		}
		let base = format!(
			"{} {who} in {} is {}; the {opening} can pass {}, so at most about {} could pass in that time, and the number claimed would take at least {}",
			sig4(count),
			duration(time),
			per.show(required),
			per.show(available),
			sig4(most.floor()),
			if available > 0.0 {
				duration(count / available)
			} else {
				"longer than any time".to_owned()
			},
		);
		match verdict {
			Verdict::Holds => {
				format!(
					"{base}: it needs {} of what can pass.",
					pct(required / available.max(1e-12))
				)
			}
			Verdict::Strained => {
				format!(
					"{base}: it needs {} of what can pass, so only if everything ran at its best.",
					pct(required / available.max(1e-12))
				)
			}
			Verdict::CantTell => {
				format!(
					"{base}: more than the usual capacity, but within the most the {opening} could pass at the generous ceiling the check allows ({}), so the check cannot rule it out.",
					per.show(best_available)
				)
			}
			Verdict::Breaks => {
				format!(
					"{base}: more than even the generous ceiling the check allows ({}, {}) could pass, at which it would still take {}.",
					per.show(best_available),
					if kind == 1 {
						"one vehicle a second in every lane"
					} else {
						"2 people a second through each metre of width"
					},
					duration(count / best_available)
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
