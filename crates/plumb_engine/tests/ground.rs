//! Known-answer tests for the four instruments for events on the ground: `route.time`,
//! `flow.capacity`, `sight.obstruction` and `timeline.order`. Every expected number comes from a
//! source named beside it, from arithmetic done here, or from another instrument that must agree.
#![allow(missing_docs, clippy::unreadable_literal, clippy::float_cmp)]

use plumb_engine::BreakPointRequest;
use plumb_engine::EngineError;
use plumb_engine::Finding;
use plumb_engine::Inputs;
use plumb_engine::InstrumentId as I;
use plumb_engine::RobustnessRequest;
use plumb_engine::Verdict;
use plumb_engine::break_point;
use plumb_engine::break_point_search;
use plumb_engine::evaluate;
use plumb_engine::instruments::flow_capacity::jam_density;
use plumb_engine::instruments::flow_capacity::peak_density;
use plumb_engine::instruments::flow_capacity::specific_flow;
use plumb_engine::instruments::sight_obstruction::line_height;
use plumb_engine::math::R_EARTH;
use plumb_engine::robustness;

fn fact(f: &Finding, key: &str) -> f64 {
	f.fact(key)
		.unwrap_or_else(|| panic!("no fact {key} in {}", f.summary))
		.value
}

fn close(actual: f64, expected: f64, tolerance: f64, what: &str) {
	assert!(
		(actual - expected).abs() <= tolerance,
		"{what}: {actual} against {expected}"
	);
}

// ---- route.time ----------------------------------------------------------------------------

fn drive(length: f64, seconds: f64, mode: f64, road: f64) -> Inputs {
	Inputs::new()
		.with("route_length", length)
		.with("time_available", seconds)
		.with("mode", mode)
		.with("road_type", road)
}

#[test]
fn a_route_needs_its_length_over_the_time_left_for_moving() {
	// The 1971 Cannonball run: 4 608 km in 35 h 54 min (Wikipedia), 129 240 s: 35.654 m/s.
	let f = evaluate(I::RouteTime, &drive(4_608_000.0, 129_240.0, 4.0, 3.0)).unwrap();
	close(
		fact(&f, "required_speed"),
		4_608_000.0 / 129_240.0,
		1e-9,
		"speed",
	);
	// With 40 minutes lost before moving, the same route has to be covered in the rest.
	let f = evaluate(
		I::RouteTime,
		&drive(4_608_000.0, 129_240.0, 4.0, 3.0).with("departure_delay", 2_400.0),
	)
	.unwrap();
	close(
		fact(&f, "required_speed"),
		4_608_000.0 / (129_240.0 - 2_400.0),
		1e-9,
		"speed after a delay",
	);
	close(
		fact(&f, "moving_time"),
		129_240.0 - 2_400.0,
		1e-9,
		"moving time",
	);
	// A delay that takes all the time is refused.
	let e = evaluate(
		I::RouteTime,
		&drive(1_000.0, 600.0, 4.0, 3.0).with("departure_delay", 600.0),
	)
	.unwrap_err();
	assert!(matches!(e, EngineError::Inconsistent { .. }));
}

#[test]
fn only_a_speed_limit_for_the_stated_equipment_can_break_a_route() {
	let car = |speed| drive(3_600_000.0, 3_600_000.0 / speed, 4.0, 3.0);
	let check = |input| evaluate(I::RouteTime, &input).unwrap();

	assert_eq!(check(car(20.0)).verdict, Verdict::Holds);
	assert_eq!(check(car(31.0)).verdict, Verdict::Strained);
	for speed in [50.0, 100.0, 400.0] {
		assert_eq!(check(car(speed)).verdict, Verdict::CantTell);
	}
	let porsche = |speed| {
		car(speed)
			.with("speed_evidence", 1.0)
			.with("route_length_error_bound", 0.1)
	};
	assert_eq!(check(porsche(100.0)).verdict, Verdict::Breaks);
	assert_eq!(check(porsche(90.0)).verdict, Verdict::CantTell);
	assert!(evaluate(I::RouteTime, &porsche(100.0).with("mode", 5.0)).is_err());

	let lorry = drive(2_000_000.0, 28_800.0, 5.0, 3.0);
	assert_eq!(check(lorry.clone()).verdict, Verdict::CantTell);
	assert_eq!(
		check(
			lorry
				.with("speed_evidence", 2.0)
				.with("route_length_error_bound", 0.1)
		)
		.verdict,
		Verdict::Breaks
	);

	let ship = drive(5_334_000.0, 86_400.0, 6.0, 3.0);
	assert_eq!(check(ship.clone()).verdict, Verdict::CantTell);
	assert_eq!(
		check(
			ship.with("speed_evidence", 3.0)
				.with("route_length_error_bound", 0.1)
		)
		.verdict,
		Verdict::Breaks
	);
}

#[test]
fn ordinary_speed_estimates_stay_ordered_and_route_inputs_are_checked() {
	for mode in 1..=5 {
		for road in 1..=3 {
			let f = evaluate(
				I::RouteTime,
				&drive(10_000.0, 1_200.0, f64::from(mode), f64::from(road)),
			)
			.unwrap();
			let typical = f.fact("typical_speed").unwrap();
			assert!(
				typical.low.unwrap() <= typical.value && typical.value <= typical.high.unwrap()
			);
			assert!(typical.value < fact(&f, "credible_speed"));
		}
	}
	assert!(evaluate(I::RouteTime, &Inputs::new().with("mode", 7.0)).is_err());
	assert!(evaluate(I::RouteTime, &Inputs::new().with("road_type", 0.0)).is_err());
	assert!(
		evaluate(
			I::RouteTime,
			&drive(1_000.0, 720.0, 3.0, 3.0).with("height_lost", 1_500.0)
		)
		.is_err()
	);
}

#[test]
fn a_suggested_shortcut_allowance_cannot_establish_a_minimum_route_length() {
	// 50 km in five minutes needs 600 km/h. Taking the suggested 10% off still needs
	// 540 km/h, but an available shortcut of 25 km could fit the car's 305 km/h limit.
	let claim = drive(50_000.0, 300.0, 4.0, 1.0).with("speed_evidence", 1.0);
	let evaluate_route = |inputs| evaluate(I::RouteTime, &inputs).unwrap().verdict;
	assert_eq!(evaluate_route(claim.clone()), Verdict::CantTell);
	assert_eq!(
		evaluate_route(claim.clone().with("route_length_error_bound", 0.1)),
		Verdict::Breaks
	);
	assert_eq!(
		evaluate_route(claim.with("route_length_error_bound", 0.5)),
		Verdict::CantTell
	);
}

#[test]
fn route_benchmarks_use_the_selected_course_and_shortest_route() {
	let sprint = drive(100.0, 8.0, 2.0, 3.0)
		.with("record_class", 2.0)
		.with("route_length_error_bound", 0.0);
	let f = evaluate(I::RouteTime, &sprint).unwrap();
	close(fact(&f, "record_speed"), 100.0 / 9.58, 1e-9, "record speed");
	assert_eq!(f.verdict, Verdict::CantTell, "{}", f.summary);
	let steep = evaluate(I::RouteTime, &sprint.with("height_lost", 1.0)).unwrap();
	assert!(steep.fact("record_speed").is_none());
	let ordinary = evaluate(I::RouteTime, &drive(5_000.0, 3_600.0, 1.0, 3.0)).unwrap();
	assert_eq!(ordinary.verdict, Verdict::Holds);
	assert!((fact(&ordinary, "share_of_typical") - 1.0).abs() < 0.1);
}

#[test]
fn route_break_points_measure_the_shortest_path_against_the_vehicle_limit() {
	let req: BreakPointRequest = serde_json::from_value(serde_json::json!({
		"instrument": "route.time",
		"inputs": drive(50_000.0, 1_800.0, 4.0, 3.0).with("speed_evidence", 1.0).with("route_length_error_bound", 0.1),
		"key": "time_available",
		"goal": "breaks"
	}))
	.unwrap();
	let c = break_point(&req).unwrap().below.unwrap();
	let expected = 50_000.0 * 0.9 / (305.0 / 3.6);
	close(c.value, expected, 1e-6, "time at the vehicle limit");
}

// ---- flow.capacity -------------------------------------------------------------------------

fn cars(count: f64, hours: f64, lanes: f64) -> Inputs {
	Inputs::new()
		.with("kind", 1.0)
		.with("count", count)
		.with("time_available", hours * 3600.0)
		.with("lanes", lanes)
}

fn crowd(count: f64, minutes: f64, width: f64) -> Inputs {
	Inputs::new()
		.with("kind", 2.0)
		.with("count", count)
		.with("time_available", minutes * 60.0)
		.with("width", width)
}

#[test]
fn a_road_passes_its_lanes_times_the_capacity_of_one() {
	// Highway Capacity Manual: 2 250 to 2 400 passenger cars per hour per lane on a freeway; the
	// instrument's likely value is 2 300. Two lanes pass 4 600 an hour.
	let at = |count: f64| evaluate(I::FlowCapacity, &cars(count, 1.0, 2.0)).unwrap();
	close(
		fact(&at(1.0), "most_that_could_pass"),
		4_600.0,
		1e-6,
		"two lanes in an hour",
	);
	assert_eq!(at(3_000.0).verdict, Verdict::Holds);
	assert_eq!(at(4_500.0).verdict, Verdict::Strained);
	for count in [4_700.0, 7_100.0, 7_300.0] {
		assert_eq!(at(count).verdict, Verdict::CantTell);
	}
	let constrained = evaluate(
		I::FlowCapacity,
		&cars(7_300.0, 1.0, 2.0).with("minimum_headway", 1.0),
	)
	.unwrap();
	assert_eq!(
		constrained.verdict,
		Verdict::Breaks,
		"{}",
		constrained.summary
	);
	close(
		fact(&constrained, "maximum_passage_count"),
		7_202.0,
		0.0,
		"including each lane's first passage",
	);
	// Time scales it: half an hour, half the vehicles.
	let half = evaluate(I::FlowCapacity, &cars(2_300.0, 0.5, 2.0)).unwrap();
	close(fact(&half, "time_needed"), 1_800.0, 1e-6, "time needed");
}

#[test]
fn a_queue_cuts_the_capacity_by_the_drop_and_the_best_case_uses_the_least_drop() {
	// The manual works its examples with a 7% capacity drop: 2 300 × 0.93 = 2 139 per lane.
	let queued = evaluate(I::FlowCapacity, &cars(1_900.0, 1.0, 1.0).with("queue", 1.0)).unwrap();
	close(
		fact(&queued, "capacity_per_lane"),
		2_300.0 * 0.93 / 3600.0,
		1e-9,
		"per lane",
	);
	assert_eq!(queued.verdict, Verdict::Holds);
	// 2 200 an hour passes in free flow but not through a queue; the best case (one vehicle a
	// second, less a 3% drop) does fit it, so the answer is that the model cannot tell.
	let queued = evaluate(I::FlowCapacity, &cars(2_200.0, 1.0, 1.0).with("queue", 1.0)).unwrap();
	assert_eq!(queued.verdict, Verdict::CantTell, "{}", queued.summary);
	let free = evaluate(I::FlowCapacity, &cars(2_200.0, 1.0, 1.0)).unwrap();
	assert!(free.verdict.is_consistent());
	let queued = evaluate(I::FlowCapacity, &cars(3_400.0, 1.0, 1.0).with("queue", 1.0)).unwrap();
	assert_eq!(queued.verdict, Verdict::CantTell, "{}", queued.summary);
	let queued = evaluate(I::FlowCapacity, &cars(3_500.0, 1.0, 1.0).with("queue", 1.0)).unwrap();
	assert_eq!(queued.verdict, Verdict::CantTell, "{}", queued.summary);
}

#[test]
fn a_crowd_passes_at_most_1_3_people_a_second_a_metre_at_about_1_9_a_square_metre() {
	// SFPE Handbook ch. 59: S = k − a·k·D with a = 0.266; the greatest specific flow is about
	// 1.3 persons/s/m, at about 1.9 persons/m².
	close(peak_density(), 1.88, 0.01, "density at the peak flow");
	close(jam_density(), 3.76, 0.01, "the stopping density");
	close(
		specific_flow(peak_density(), 1.38),
		1.3,
		0.01,
		"the peak flow",
	);
	assert_eq!(specific_flow(jam_density(), 1.38), 0.0);
	assert_eq!(specific_flow(5.0, 1.38), 0.0);
	// The flow rises to the peak and falls on either side.
	assert!(specific_flow(1.0, 1.38) < specific_flow(1.88, 1.38));
	assert!(specific_flow(3.0, 1.38) < specific_flow(1.88, 1.38));

	// Through a 3 m door (2.7 m effective) at the likely density of 1.9: 2.7 × 1.297 = 3.50 a second.
	let f = evaluate(I::FlowCapacity, &crowd(1.0, 1.0, 3.0)).unwrap();
	close(fact(&f, "effective_width"), 2.7, 1e-9, "effective width");
	close(
		fact(&f, "capacity_rate"),
		2.7 * specific_flow(1.9, 1.38),
		1e-9,
		"people a second through the door",
	);
	// 2 000 people in ten minutes is 3.3 a second: just inside it.
	let f = evaluate(I::FlowCapacity, &crowd(2_000.0, 10.0, 3.0)).unwrap();
	assert_eq!(f.verdict, Verdict::Strained, "{}", f.summary);
	// The same 2 000 at a density of 3.0, inside the plausible range, is past the usual capacity
	// (0.84 a second a metre), but the density is uncertain and the best case is not tied to it.
	let dense = evaluate(
		I::FlowCapacity,
		&crowd(2_000.0, 10.0, 3.0).with("crowd_density", 3.0),
	)
	.unwrap();
	assert_eq!(dense.verdict, Verdict::CantTell, "{}", dense.summary);
	let f = evaluate(I::FlowCapacity, &crowd(5_000.0, 10.0, 3.0)).unwrap();
	assert_eq!(f.verdict, Verdict::CantTell, "{}", f.summary);
	close(
		fact(&f, "best_capacity_rate"),
		1.5 * 2.82 / (4.0 * 0.266),
		1e-9,
		"favourable estimate",
	);
	// At or past the density where the handbook's line reaches zero, the model says nothing about
	// how the crowd moves: 100 people through a 3 m door in ten minutes at 4 a square metre is Can't
	// tell, not a flow of zero and an "unbounded time".
	for density in [3.8, 4.0, 6.0] {
		let stuck = evaluate(
			I::FlowCapacity,
			&crowd(100.0, 10.0, 3.0).with("crowd_density", density),
		)
		.unwrap();
		assert_eq!(
			stuck.verdict,
			Verdict::CantTell,
			"{density}: {}",
			stuck.summary
		);
		assert!(
			stuck.summary.contains("outside its usable range"),
			"{}",
			stuck.summary
		);
		assert!(!stuck.summary.contains("unbounded"), "{}", stuck.summary);
	}
	// Wider exits pass proportionally more (the unused edge is the same).
	let wide = evaluate(I::FlowCapacity, &crowd(1.0, 1.0, 6.3)).unwrap();
	close(
		fact(&wide, "capacity_rate") / fact(&f, "capacity_rate"),
		6.0 / 2.7,
		1e-9,
		"a door 3.3 m wider",
	);
}

// ---- sight.obstruction ---------------------------------------------------------------------

fn sight(h_o: f64, h_t: f64, dist: f64, k: f64, obstruction: f64, at: f64) -> Inputs {
	Inputs::new()
		.with("observer_height", h_o)
		.with("target_height", h_t)
		.with("distance", dist)
		.with("refraction_coefficient", k)
		.with("obstruction_height", obstruction)
		.with("obstruction_distance", at)
}

#[test]
fn the_line_over_a_point_is_the_straight_line_less_the_bulge_of_the_earth() {
	// Two points 100 m up, 20 km apart: at the middle the line is 100 m up less the bulge
	// x(D − x)/(2R) = 10 km × 10 km / (2 × 6 371 km) = 7.85 m.
	let h = line_height(R_EARTH, 100.0, 100.0, 20_000.0, 10_000.0);
	close(
		h,
		100.0 - 1.0e8 / (2.0 * R_EARTH),
		0.05,
		"the middle of the line",
	);
	// At the ends it is the heights themselves.
	close(
		line_height(R_EARTH, 100.0, 250.0, 20_000.0, 0.0),
		100.0,
		1e-6,
		"start",
	);
	close(
		line_height(R_EARTH, 100.0, 250.0, 20_000.0, 20_000.0),
		250.0,
		1e-6,
		"end",
	);
	// A line from the ground to the ground dips under the surface by the same bulge.
	close(
		line_height(R_EARTH, 0.0, 0.0, 20_000.0, 10_000.0),
		-1.0e8 / (2.0 * R_EARTH),
		0.05,
		"chord of the Earth",
	);
	// Carried on past the second point, a line keeps climbing in a straight line: through the
	// grazing point and on, the height at the target is what the line through the observer and the
	// obstruction's top gives.
	let on = line_height(R_EARTH, 2.0, 40.0, 5_000.0, 10_000.0);
	assert!(on > 40.0);
}

#[test]
fn with_nothing_in_the_way_it_agrees_with_the_horizon_instrument() {
	// The rule: an obstruction of height zero cannot block the view, so the verdict and the curve's
	// margin must be those of sight.horizon, wherever the obstruction stands.
	let mut checked = 0;
	for bound in [None, Some(0.2)] {
		let with_bound = |inputs: Inputs| {
			match bound {
				Some(bound) => inputs.with("refraction_upper_bound", bound),
				None => inputs,
			}
		};
		for h_o in [1.7, 100.0, 2_827.7, 400_000.0] {
			for h_t in [0.0, 100.0, 3_883.0] {
				let reach = plumb_engine::instruments::sight_horizon::horizon_distance(h_o, 0.13)
					+ plumb_engine::instruments::sight_horizon::horizon_distance(h_t, 0.13);
				for share in [0.5, 0.9, 0.98, 1.0, 1.02, 1.1, 1.6] {
					for k in [0.0, 0.13, 0.2] {
						let dist = (reach * share).max(10.0);
						for at in [0.1, 0.5, 0.9] {
							let ob = evaluate(
								I::SightObstruction,
								&with_bound(sight(h_o, h_t, dist, k, 0.0, (dist * at).max(1.0))),
							)
							.unwrap();
							let hor = evaluate(
								I::SightHorizon,
								&with_bound(
									Inputs::new()
										.with("observer_height", h_o)
										.with("target_height", h_t)
										.with("distance", dist)
										.with("refraction_coefficient", k),
								),
							)
							.unwrap();
							assert_eq!(
								ob.verdict, hor.verdict,
								"h_o {h_o} h_t {h_t} dist {dist} k {k} at {at} bound {bound:?}: {} / {}",
								ob.summary, hor.summary
							);
							let m = ob
								.margins
								.iter()
								.find(|m| m.label.starts_with("Claimed distance"))
								.unwrap();
							assert_eq!(m.utilisation, hor.margins[0].utilisation);
							close(
								fact(&ob, "max_sight_distance"),
								fact(&hor, "max_sight_distance"),
								1e-6,
								"reach",
							);
							checked += 1;
						}
					}
				}
			}
		}
	}
	assert!(checked > 1_400);
}

#[test]
fn a_ridge_above_the_line_of_sight_blocks_the_view_and_a_low_one_does_not() {
	// 10 m eye, 100 m target, 30 km apart, no bending of light. At 10 km the straight line is at
	// 10 + 90/3 = 40 m, less the bulge 10 km × 20 km / (2R) = 15.7 m: 24.3 m.
	let base = sight(10.0, 100.0, 30_000.0, 0.0, 0.0, 10_000.0)
		.with("height_error_bound", 4.0)
		.with("refraction_upper_bound", 0.2);
	let f = evaluate(I::SightObstruction, &base).unwrap();
	close(
		fact(&f, "line_height_at_obstruction"),
		40.0 - 1.0e4 * 2.0e4 / (2.0 * R_EARTH),
		0.05,
		"line over the obstruction",
	);
	let height = |h: f64| {
		evaluate(
			I::SightObstruction,
			&base.clone().with("obstruction_height", h),
		)
		.unwrap()
	};
	assert_eq!(height(5.0).verdict, Verdict::Holds);
	assert!(height(20.0).verdict.is_consistent());
	// Higher than the line, by more than the map's height error and the strongest bending allow.
	let blocked = height(60.0);
	assert_eq!(blocked.verdict, Verdict::Breaks, "{}", blocked.summary);
	assert!(blocked.summary.contains("blocks"), "{}", blocked.summary);
	// A taller obstruction can only make it worse.
	let order =
		[5.0, 15.0, 22.0, 26.0, 40.0, 80.0].map(|h| height(h).verdict.severity().unwrap_or(1));
	assert!(order.windows(2).all(|w| w[0] <= w[1]), "{order:?}");
	// The lowest target height that shows over the ridge, carried on to the target, puts the
	// grazing line exactly over the ridge's top.
	let least = fact(&blocked, "lowest_visible_target_height");
	let again = evaluate(
		I::SightObstruction,
		&base
			.with("obstruction_height", 60.0)
			.with("target_height", least),
	)
	.unwrap();
	close(
		fact(&again, "line_height_at_obstruction"),
		60.0,
		0.01,
		"the grazing line passes over the ridge's top",
	);
}

#[test]
fn a_low_obstruction_where_the_line_dips_below_the_sea_is_cant_tell() {
	// Two people 2 m up, 11 km apart, a 0.5 m obstruction half-way, k = 0.13. The line is 6.5 cm
	// below sea level there with the usual bending and 10 cm above it with the strongest (0.2): the
	// 0.5 m lies inside its own 4 m uncertainty, so whether it blocks cannot be told.
	let f = evaluate(
		I::SightObstruction,
		&sight(2.0, 2.0, 11_000.0, 0.13, 0.5, 5_500.0),
	)
	.unwrap();
	assert!(fact(&f, "line_height_at_obstruction") < 0.0);
	assert!(fact(&f, "line_height_at_obstruction_with_bending") > 0.0);
	assert_eq!(f.verdict, Verdict::CantTell, "{}", f.summary);
	// With nothing in the way the same scene is Can't tell too, and says why: the curve, not an
	// obstruction, and with no meaningless percentage.
	let none = evaluate(
		I::SightObstruction,
		&sight(2.0, 2.0, 11_000.0, 0.13, 0.0, 5_500.0),
	)
	.unwrap();
	assert_eq!(none.verdict, Verdict::CantTell, "{}", none.summary);
	assert!(none.summary.contains("usual estimate"), "{}", none.summary);
	assert!(!none.summary.contains('%'), "{}", none.summary);
}

#[test]
fn the_best_case_is_never_worse_than_the_usual_reading() {
	// 100 m at both ends, 60 km apart, an obstruction at 30 km, and k = 0.5, above the plausible
	// range (ducting). The best case must bend light at least as much as the value given.
	let at = |h: f64| {
		evaluate(
			I::SightObstruction,
			&sight(100.0, 100.0, 60_000.0, 0.5, h, 30_000.0)
				.with("height_error_bound", 4.0)
				.with("refraction_upper_bound", 0.5),
		)
		.unwrap()
	};
	let f = at(66.0);
	let line = fact(&f, "line_height_at_obstruction");
	assert!(fact(&f, "line_height_at_obstruction_with_bending") >= line);
	// 66 m is a metre or two above the line, inside its own 4 m uncertainty: Can't tell, not Breaks.
	assert!((66.0 - line) > 0.0 && (66.0 - line) < 4.0, "{line}");
	assert_eq!(f.verdict, Verdict::CantTell, "{}", f.summary);
	// 4 m lower it clears by less than the uncertainty: Strained.
	assert_eq!(at(62.0).verdict, Verdict::Strained);
	// Well above the line plus the uncertainty: Breaks.
	assert_eq!(at(line + 10.0).verdict, Verdict::Breaks);
}

#[test]
fn heights_are_above_sea_level_and_say_so() {
	// The eye height here is the ground's height plus the eye's: a person on a 300 m hill types 301.7.
	let spec = plumb_engine::describe(I::SightObstruction);
	for key in ["observer_height", "target_height", "obstruction_height"] {
		let input = spec.inputs.iter().find(|i| i.key == key).unwrap();
		assert!(
			input.label.contains("above sea level") || input.help.contains("above sea level"),
			"{key}: {} / {}",
			input.label,
			input.help
		);
		assert!(
			!input.label.contains("above the ground"),
			"{key}: {}",
			input.label
		);
	}
	let eye = spec
		.inputs
		.iter()
		.find(|i| i.key == "observer_height")
		.unwrap();
	assert!(
		!eye.plausible.is_spread(),
		"an eye height above sea level has no generic spread"
	);
	// The scene of the review: a 300 m hill, eye 1.7 m above it, a 400 m target at 20 km and a
	// 250 m ridge at 5 km. Over the hill the line clears the ridge with room to spare.
	let f = evaluate(
		I::SightObstruction,
		&sight(301.7, 400.0, 20_000.0, 0.13, 250.0, 5_000.0),
	)
	.unwrap();
	assert_eq!(f.verdict, Verdict::Holds, "{}", f.summary);
}

#[test]
fn the_verdict_turns_on_the_clearance_not_on_the_height_of_the_scene() {
	// The same 2 km sight line passing 9.9 m over an obstruction 1 km out, at sea level and with
	// everything 3 000 m higher.
	let verdict_at = |base: f64| {
		let probe = evaluate(
			I::SightObstruction,
			&sight(base + 10.0, base + 10.0, 2_000.0, 0.13, 1.0, 1_000.0),
		)
		.unwrap();
		let line = fact(&probe, "line_height_at_obstruction");
		let f = evaluate(
			I::SightObstruction,
			&sight(base + 10.0, base + 10.0, 2_000.0, 0.13, line - 9.9, 1_000.0),
		)
		.unwrap();
		close(fact(&f, "clearance"), 9.9, 1e-6, "clearance");
		f.verdict
	};
	assert_eq!(verdict_at(0.0), Verdict::Holds);
	assert_eq!(verdict_at(3_000.0), Verdict::Holds);
	// And a clearance inside the 4 m uncertainty is Strained at either height.
	let strained_at = |base: f64| {
		let probe = evaluate(
			I::SightObstruction,
			&sight(base + 10.0, base + 10.0, 2_000.0, 0.13, 1.0, 1_000.0),
		)
		.unwrap();
		let line = fact(&probe, "line_height_at_obstruction");
		evaluate(
			I::SightObstruction,
			&sight(base + 10.0, base + 10.0, 2_000.0, 0.13, line - 2.0, 1_000.0),
		)
		.unwrap()
		.verdict
	};
	assert_eq!(strained_at(0.0), Verdict::Strained);
	assert_eq!(strained_at(3_000.0), Verdict::Strained);
}

#[test]
fn an_obstruction_must_stand_between_the_two() {
	let bad = evaluate(
		I::SightObstruction,
		&sight(2.0, 100.0, 10_000.0, 0.13, 5.0, 10_000.0),
	)
	.unwrap_err();
	assert!(matches!(bad, EngineError::Inconsistent { .. }));
	let ok = evaluate(
		I::SightObstruction,
		&sight(2.0, 100.0, 10_000.0, 0.13, 5.0, 9_999.0),
	);
	assert!(ok.is_ok());
}

// ---- timeline.order ------------------------------------------------------------------------

const EPOCH: f64 = 1_700_000_000.0;

fn times(gap: f64, min: f64, u1: f64, u2: f64) -> Inputs {
	Inputs::new()
		.with("first_time", EPOCH)
		.with("second_time", EPOCH + gap)
		.with("first_uncertainty", u1)
		.with("second_uncertainty", u2)
		.with("min_gap", min)
}

#[test]
fn two_times_are_consistent_when_the_gap_covers_the_least_time_needed() {
	let f = evaluate(I::TimelineOrder, &times(300.0, 300.0, 0.0, 0.0)).unwrap();
	assert_eq!(f.verdict, Verdict::Holds);
	close(fact(&f, "shortfall"), 0.0, 0.0, "no shortfall");
	let f = evaluate(I::TimelineOrder, &times(900.0, 300.0, 0.0, 0.0)).unwrap();
	close(fact(&f, "time_to_spare"), 600.0, 1e-9, "time to spare");
	// With no uncertainty at all, the smallest shortfall breaks it.
	let f = evaluate(I::TimelineOrder, &times(299.0, 300.0, 0.0, 0.0)).unwrap();
	assert_eq!(f.verdict, Verdict::Breaks, "{}", f.summary);
}

#[test]
fn a_shortfall_is_judged_against_the_errors_two_clocks_can_make_up() {
	// Uncertainties of 3 s each: the usual allowance is √18 = 4.243 s, the most 6 s.
	let at = |shortfall: f64| {
		evaluate(I::TimelineOrder, &times(300.0 - shortfall, 300.0, 3.0, 3.0)).unwrap()
	};
	let f = at(3.0);
	close(
		fact(&f, "usual_allowance"),
		18.0_f64.sqrt(),
		1e-9,
		"usual allowance",
	);
	close(
		fact(&f, "most_generous_allowance"),
		6.0,
		1e-9,
		"most generous allowance",
	);
	assert_eq!(f.verdict, Verdict::Holds); // 3 / 4.243 = 0.71
	assert_eq!(at(4.0).verdict, Verdict::Strained); // 0.94
	assert_eq!(at(5.0).verdict, Verdict::CantTell); // beyond 4.243 but within 6
	assert_eq!(at(6.5).verdict, Verdict::Breaks); // beyond 6
	// The answer does not depend on when it happened, to a tenth of a millisecond at this epoch.
	let near = evaluate(
		I::TimelineOrder,
		&Inputs::new()
			.with("first_time", 1_000.0)
			.with("second_time", 1_295.0)
			.with("first_uncertainty", 3.0)
			.with("second_uncertainty", 3.0)
			.with("min_gap", 300.0),
	)
	.unwrap();
	assert_eq!(near.verdict, at(5.0).verdict);
	// The possible gap runs from the least to the most the errors allow.
	let range = at(5.0).fact("reported_gap").unwrap().clone();
	close(range.low.unwrap(), 295.0 - 6.0, 1e-9, "least gap");
	close(range.high.unwrap(), 295.0 + 6.0, 1e-9, "greatest gap");
}

#[test]
fn a_second_time_before_the_first_is_a_large_shortfall() {
	// Reported 100 s before the first event, with 30 s each of uncertainty and no least time.
	let f = evaluate(I::TimelineOrder, &times(-100.0, 0.0, 30.0, 30.0)).unwrap();
	assert_eq!(f.verdict, Verdict::Breaks, "{}", f.summary);
	close(fact(&f, "shortfall"), 100.0, 1e-9, "shortfall");
	assert!(f.summary.contains("before the first"), "{}", f.summary);
	// Within the usual allowance of two clocks 30 s out each (42 s) the order can still be right;
	// between that and the most they could be out by (60 s), it cannot be told.
	let within = evaluate(I::TimelineOrder, &times(-20.0, 0.0, 30.0, 30.0)).unwrap();
	assert_eq!(within.verdict, Verdict::Holds, "{}", within.summary);
	let edge = evaluate(I::TimelineOrder, &times(-50.0, 0.0, 30.0, 30.0)).unwrap();
	assert_eq!(edge.verdict, Verdict::CantTell, "{}", edge.summary);
	// A report that is exactly equal, with no least time, is in order.
	let same = evaluate(I::TimelineOrder, &times(0.0, 0.0, 0.0, 0.0)).unwrap();
	assert_eq!(same.verdict, Verdict::Holds);
}

#[test]
fn the_windows_show_where_each_event_could_have_been() {
	let f = evaluate(I::TimelineOrder, &times(300.0, 120.0, 2.0, 5.0)).unwrap();
	assert_eq!(f.windows.len(), 3);
	close(f.windows[0].start_s, EPOCH - 2.0, 1e-6, "first start");
	close(f.windows[0].end_s, EPOCH + 2.0, 1e-6, "first end");
	close(f.windows[1].start_s, EPOCH + 295.0, 1e-6, "second start");
	close(
		f.windows[2].start_s,
		EPOCH - 2.0 + 120.0,
		1e-6,
		"earliest second",
	);
}

// ---- all four -------------------------------------------------------------------------------

#[test]
fn the_new_instruments_support_break_points_and_robustness() {
	for (id, key) in [
		(I::RouteTime, "time_available"),
		(I::FlowCapacity, "count"),
		(I::SightObstruction, "obstruction_height"),
		(I::TimelineOrder, "min_gap"),
	] {
		let req: BreakPointRequest = serde_json::from_value(serde_json::json!({
			"instrument": id, "inputs": {}, "key": key, "goal": "any_change"
		}))
		.unwrap();
		let found = break_point_search(&req).unwrap();
		// Scanned, so the answer says how coarse the scan was.
		assert!(found.below.probes > 0 || found.above.probes > 0, "{id}");
		let rob: RobustnessRequest = serde_json::from_value(serde_json::json!({
			"instrument": id, "samples": 200, "seed": 7
		}))
		.unwrap();
		let r = robustness(&rob).unwrap();
		assert_eq!(r.samples, 200);
		assert!(r.summary.contains("200"), "{id}: {}", r.summary);
	}
}
