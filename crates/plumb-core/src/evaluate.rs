//! Tests accounts against the world and the evidence, and ranks them.

use std::collections::BTreeMap;
use std::collections::BTreeSet;

use crate::ENGINE_VERSION;
use crate::fire;
use crate::fire::FireRecord;
use crate::geo::circle_intersections;
use crate::geo::distance;
use crate::model::Account;
use crate::model::Assertion;
use crate::model::BlindSpot;
use crate::model::CONTRACT_VERSION;
use crate::model::Case;
use crate::model::Check;
use crate::model::CheckKind;
use crate::model::Comparison;
use crate::model::Grade;
use crate::model::LngLat;
use crate::model::Measurement;
use crate::model::Mode;
use crate::model::Place;
use crate::model::RankedAccount;
use crate::model::TimeRange;
use crate::model::Verdict;
use crate::model::When;
use crate::physics::Tension;
use crate::physics::gait_for;
use crate::physics::leg_physics;
use crate::physics::shadow_bearing;
use crate::physics::shadow_time_windows;
use crate::physics::sound_range;
use crate::physics::sun_position;
use crate::streets::Router;
use crate::text;
use crate::text::Clock;

/// Air temperature assumed when a case gives none, °C.
const DEFAULT_TEMPERATURE_C: f64 = 15.0;
/// Gaps between observations shorter than this are not blind spots, ms.
const MIN_BLIND_SPOT_MS: i64 = 60_000;
/// Shadow search runs this far either side of the claimed time, ms.
const SHADOW_SEARCH_MS: i64 = 12 * 3_600_000;
const SHADOW_STEP_MS: i64 = 30_000;

/// Everything physical a case needs, loaded once.
#[derive(Debug, Clone, Default)]
pub struct World {
	/// Street routing, when the case has a street graph.
	pub streets: Option<Router>,
	/// Satellite fire record, when the case has one.
	pub fire: Option<FireRecord>,
}

/// Why a case's world could not be loaded.
#[derive(Debug, thiserror::Error)]
pub enum WorldError {
	/// A referenced file could not be read.
	#[error("cannot read {path}: {reason}")]
	Read {
		/// Path as written in the case.
		path: String,
		/// What went wrong.
		reason: String,
	},
	/// The street graph is malformed.
	#[error(transparent)]
	Streets(#[from] crate::streets::StreetsError),
	/// The fire record is malformed.
	#[error(transparent)]
	Fire(#[from] crate::fire::FireError),
}

impl World {
	/// Loads the files a case references. `read` maps a path as written in the case
	/// (relative to the case file) to its text, so the engine itself does no I/O.
	///
	/// # Errors
	///
	/// When a referenced file cannot be read or parsed.
	pub fn load(
		case: &Case,
		mut read: impl FnMut(&str) -> Result<String, String>,
	) -> Result<Self, WorldError> {
		let mut fetch = |path: &str| {
			read(path).map_err(|reason| {
				WorldError::Read {
					path: path.to_owned(),
					reason,
				}
			})
		};
		let streets = match &case.world.streets {
			Some(path) => {
				Some(Router::new(
					crate::streets::StreetGraph::from_json(&fetch(path)?)?,
					&case.world.crowds,
				))
			}
			None => None,
		};
		let fire = match &case.world.incident {
			Some(path) => Some(FireRecord::from_json(&fetch(path)?)?),
			None => None,
		};
		Ok(Self { streets, fire })
	}
}

/// Why an account could not be tested.
#[derive(Debug, thiserror::Error)]
pub enum EvaluateError {
	/// The account names a claim the case does not have.
	#[error("account {account} accepts unknown claim {claim}")]
	UnknownClaim {
		/// Account id.
		account: String,
		/// Claim id.
		claim: String,
	},
	/// The account belongs to another case.
	#[error("account {account} is for case {expected}, not {actual}")]
	WrongCase {
		/// Account id.
		account: String,
		/// The account's case.
		expected: String,
		/// The case given.
		actual: String,
	},
}

/// One movement leg as simulated, for drawing.
#[derive(Debug, Clone, PartialEq)]
pub struct Leg {
	/// Role that moved.
	pub subject: String,
	/// Assertion id at the start.
	pub from: String,
	/// Assertion id at the end.
	pub to: String,
	/// Start instant.
	pub from_time: i64,
	/// End instant.
	pub to_time: i64,
	/// Ground path.
	pub path: Vec<LngLat>,
	/// Grade of the leg.
	pub grade: Grade,
}

/// A verdict plus the simulated movement behind it.
#[derive(Debug, Clone, PartialEq)]
pub struct Evaluation {
	/// The contract verdict.
	pub verdict: Verdict,
	/// Movement legs, in time order per subject.
	pub legs: Vec<Leg>,
}

struct Tested {
	id: String,
	assertion: Assertion,
}

/// Tests one account against its case.
///
/// # Errors
///
/// When the account belongs to another case or accepts a claim the case lacks.
pub fn evaluate(
	case: &Case,
	account: &Account,
	world: &World,
) -> Result<Evaluation, EvaluateError> {
	if account.case_id != case.id {
		return Err(EvaluateError::WrongCase {
			account: account.id.clone(),
			expected: account.case_id.clone(),
			actual: case.id.clone(),
		});
	}
	let mut tested = Vec::new();
	for id in &account.accepts {
		let claim = case
			.claims
			.iter()
			.find(|claim| &claim.id == id)
			.ok_or_else(|| {
				EvaluateError::UnknownClaim {
					account: account.id.clone(),
					claim: id.clone(),
				}
			})?;
		tested.push(Tested {
			id: claim.id.clone(),
			assertion: claim.assertion.clone(),
		});
	}
	for (i, assertion) in account.hypotheses.iter().enumerate() {
		tested.push(Tested {
			id: format!("hypothesis:{i}"),
			assertion: assertion.clone(),
		});
	}

	let clock = Clock::new(&case.time_zone);
	let temperature = case.world.temperature_c;
	let mut checks = Vec::new();
	let legs = movement_checks(&tested, world, &clock, &mut checks);
	sound_checks(&tested, temperature, &mut checks);
	shadow_checks(&tested, &clock, &mut checks);
	fire_checks(&tested, world, &clock, &mut checks);

	let grade = overall(&checks);
	let headline = headline(grade, &checks);
	let mut assumptions: BTreeSet<String> = account.assumptions.iter().cloned().collect();
	assumptions.extend(
		checks
			.iter()
			.flat_map(|check| check.assumptions.iter().cloned()),
	);
	if temperature.is_none() && checks.iter().any(|c| c.kind == CheckKind::Sound) {
		assumptions.insert(format!(
			"Air at {DEFAULT_TEMPERATURE_C} °C for the speed of sound."
		));
	}

	Ok(Evaluation {
		verdict: Verdict {
			contract: CONTRACT_VERSION.to_owned(),
			engine: ENGINE_VERSION.to_owned(),
			account_id: account.id.clone(),
			case_id: case.id.clone(),
			grade,
			headline,
			checks,
			assumptions: assumptions.into_iter().collect(),
			blind_spots: blind_spots(case, world),
		},
		legs,
	})
}

/// Worst of breaks and strained; otherwise holds if anything was tested at all.
fn overall(checks: &[Check]) -> Grade {
	let worst = checks.iter().map(|c| c.grade).max_by_key(|g| g.severity());
	match worst {
		Some(Grade::Breaks) => Grade::Breaks,
		Some(Grade::Strained) => Grade::Strained,
		_ if checks.iter().any(|c| c.grade == Grade::Holds) => Grade::Holds,
		_ => Grade::Unverifiable,
	}
}

fn headline(grade: Grade, checks: &[Check]) -> String {
	let first = |g: Grade| {
		checks
			.iter()
			.find(|c| c.grade == g)
			.map(|c| c.finding.clone())
	};
	match grade {
		Grade::Breaks => format!("Breaks. {}", first(Grade::Breaks).unwrap_or_default()),
		Grade::Strained => {
			format!(
				"Holds only at a stretch. {}",
				first(Grade::Strained).unwrap_or_default()
			)
		}
		Grade::Holds => "Holds. Nothing tested contradicts it.".to_owned(),
		Grade::Unverifiable => "Can't be tested. Nothing observed covers it.".to_owned(),
	}
}

fn measurement(value: f64, unit: &str) -> Measurement {
	Measurement {
		value,
		unit: unit.to_owned(),
	}
}

fn measurements(
	entries: impl IntoIterator<Item = (&'static str, f64, &'static str)>,
) -> BTreeMap<String, Measurement> {
	entries
		.into_iter()
		.map(|(name, value, unit)| (name.to_owned(), measurement(value, unit)))
		.collect()
}

fn mode_word(mode: Mode) -> &'static str {
	match mode {
		Mode::Foot => "on foot",
		Mode::Bicycle => "by bicycle",
		Mode::Transit => "by metro or bus",
		Mode::Vehicle => "by car",
	}
}

struct Presence<'a> {
	id: &'a str,
	subject: &'a str,
	place: &'a Place,
	time: &'a When,
	arrival: Mode,
}

fn presences(tested: &[Tested]) -> Vec<Presence<'_>> {
	let mut presences: Vec<Presence<'_>> = tested
		.iter()
		.filter_map(|t| {
			if let Assertion::Presence {
				subject,
				place,
				time,
				arrival,
			} = &t.assertion
			{
				Some(Presence {
					id: &t.id,
					subject,
					place,
					time,
					arrival: *arrival,
				})
			} else {
				None
			}
		})
		.collect();
	presences.sort_by(|a, b| a.subject.cmp(b.subject).then(a.time.at.cmp(&b.time.at)));
	presences
}

/// The ground between two presences: along the streets when the case has them.
struct Ground {
	path: Vec<LngLat>,
	length: f64,
	effective: f64,
	routed: bool,
}

fn ground_between(world: &World, from: LngLat, to: LngLat) -> Ground {
	if let Some(router) = &world.streets {
		let route = router.route(from, to);
		Ground {
			path: route.path,
			length: route.length,
			effective: route.effective_length,
			routed: true,
		}
	} else {
		let straight = distance(from, to);
		Ground {
			path: vec![from, to],
			length: straight,
			effective: straight,
			routed: false,
		}
	}
}

fn movement_checks(
	tested: &[Tested],
	world: &World,
	clock: &Clock,
	checks: &mut Vec<Check>,
) -> Vec<Leg> {
	let presences = presences(tested);
	let mut legs = Vec::new();
	for pair in presences.windows(2) {
		let (from, to) = (&pair[0], &pair[1]);
		if from.subject != to.subject {
			continue;
		}
		let ground = ground_between(world, from.place.position, to.place.position);
		let (check, grade) = movement_check(from, to, &ground, clock);
		checks.push(check);
		legs.push(Leg {
			subject: from.subject.to_owned(),
			from: from.id.to_owned(),
			to: to.id.to_owned(),
			from_time: from.time.at,
			to_time: to.time.at,
			path: ground.path,
			grade,
		});
	}
	legs
}

fn movement_check(
	from: &Presence<'_>,
	to: &Presence<'_>,
	ground: &Ground,
	clock: &Clock,
) -> (Check, Grade) {
	let available = (to.time.at - from.time.at) as f64 / 1000.0;
	let leg = leg_physics(ground.length, ground.effective, available, to.arrival);
	// The most generous reading of the claimed times.
	let slack = from.time.uncertainty_s + to.time.uncertainty_s;
	let generous = if available + slack > 0.0 {
		leg.minimum_time / (available + slack)
	} else {
		f64::INFINITY
	};
	let grade = if generous > 1.0 {
		Grade::Breaks
	} else if leg.ratio > 1.0 || leg.tension == Tension::Strained {
		Grade::Strained
	} else {
		Grade::Holds
	};
	let pace = if to.arrival == Mode::Foot {
		format!(", {}", gait_for(leg.required_speed))
	} else {
		String::new()
	};
	let finding = format!(
		"{} to {}: {} in {}, needing {:.1} m/s{pace}. The fastest plausible trip {} takes {}.",
		clock.clock(from.time.at),
		clock.clock(to.time.at),
		text::distance(ground.length),
		text::duration(available),
		leg.required_speed,
		mode_word(to.arrival),
		text::duration(leg.minimum_time),
	);
	let mut assumptions = vec![format!("Claimed times are accurate to ±{slack:.0} s.")];
	if !ground.routed {
		assumptions.push(
			"Straight line: this case has no street data, so the real route is longer.".to_owned(),
		);
	}
	let check = Check {
		id: format!("movement:{}->{}", from.id, to.id),
		kind: CheckKind::Movement,
		claims: vec![from.id.to_owned(), to.id.to_owned()],
		grade,
		finding,
		measurements: measurements([
			("routeLength", leg.route_length, "m"),
			("effectiveLength", leg.effective_length, "m"),
			("available", leg.available, "s"),
			("minimumTime", leg.minimum_time, "s"),
			("ratio", leg.ratio, "ratio"),
			("requiredSpeed", leg.required_speed, "m/s"),
		]),
		assumptions,
	};
	(check, grade)
}

struct Clip<'a> {
	id: &'a str,
	camera: &'a Place,
	site: LngLat,
	radius: f64,
	band: f64,
}

fn sound_checks(tested: &[Tested], temperature: Option<f64>, checks: &mut Vec<Check>) {
	let temperature = temperature.unwrap_or(DEFAULT_TEMPERATURE_C);
	let mut clips = Vec::new();
	for t in tested {
		let Assertion::FlashToBang {
			camera,
			delay_s,
			delay_uncertainty_s,
			site,
		} = &t.assertion
		else {
			continue;
		};
		let range = sound_range(*delay_s, *delay_uncertainty_s, temperature);
		let to_site = distance(camera.position, *site);
		let band = range.uncertainty + camera.uncertainty_m;
		let off = (to_site - range.radius).abs();
		let grade = if off <= band {
			Grade::Holds
		} else {
			Grade::Breaks
		};
		checks.push(Check {
			id: format!("sound:{}", t.id),
			kind: CheckKind::Sound,
			claims: vec![t.id.clone()],
			grade,
			finding: format!(
				"A {delay_s:.2} s flash-to-bang puts the camera {} ± {} from the source; the claimed site is {} away.",
				text::distance(range.radius),
				text::distance(band),
				text::distance(to_site),
			),
			measurements: measurements([
				("ringRadius", range.radius, "m"),
				("band", band, "m"),
				("distanceToSite", to_site, "m"),
				("speedOfSound", range.speed, "m/s"),
			]),
			assumptions: vec!["Audio and video in the clip are in sync.".to_owned()],
		});
		clips.push(Clip {
			id: &t.id,
			camera,
			site: *site,
			radius: range.radius,
			band,
		});
	}
	if let [first, second, ..] = clips.as_slice() {
		let points = circle_intersections(
			first.camera.position,
			first.radius,
			second.camera.position,
			second.radius,
		);
		let nearest = points
			.iter()
			.map(|&p| (p, distance(p, first.site)))
			.min_by(|a, b| a.1.total_cmp(&b.1));
		let (grade, finding, miss) =
			match nearest {
				Some((_, miss)) => {
					let grade = if miss <= first.band + second.band {
						Grade::Holds
					} else {
						Grade::Breaks
					};
					(
						grade,
						format!(
							"The two sound rings cross {} from the claimed site.",
							text::distance(miss)
						),
						miss,
					)
				}
				None => (
					Grade::Breaks,
					"The two sound rings never cross: the clips cannot both hear the same bang."
						.to_owned(),
					f64::INFINITY,
				),
			};
		checks.push(Check {
			id: format!("sound:ring-fix:{}+{}", first.id, second.id),
			kind: CheckKind::Sound,
			claims: vec![first.id.to_owned(), second.id.to_owned()],
			grade,
			finding,
			measurements: measurements([("missDistance", miss, "m")]),
			assumptions: Vec::new(),
		});
	}
}

fn shadow_checks(tested: &[Tested], clock: &Clock, checks: &mut Vec<Check>) {
	for t in tested {
		let Assertion::ShadowBearing {
			place,
			bearing_deg,
			tolerance_deg,
			claimed_time,
		} = &t.assertion
		else {
			continue;
		};
		let at = claimed_time.at;
		let windows = shadow_time_windows(
			at - SHADOW_SEARCH_MS,
			at + SHADOW_SEARCH_MS,
			*place,
			*bearing_deg,
			*tolerance_deg,
			SHADOW_STEP_MS,
		);
		let offset = windows
			.iter()
			.map(|w| {
				if at < w.start {
					w.start - at
				} else if at > w.end {
					w.end - at
				} else {
					0
				}
			})
			.min_by_key(|o| o.abs());
		let expected = shadow_bearing(sun_position(at, *place));
		let allowed = (claimed_time.uncertainty_s * 1000.0) as i64;
		let (grade, finding) = match offset {
			Some(o) if o.abs() <= allowed => {
				(
					Grade::Holds,
					format!(
						"Shadows along {bearing_deg:.0}° fit the sun at the claimed {}.",
						clock.clock(at)
					),
				)
			}
			Some(o) => {
				(
					Grade::Breaks,
					format!(
						"Shadows along {bearing_deg:.0}° fit the sun {} min {} the claimed {}; then they would fall along {expected:.0}°.",
						(o.abs() as f64 / 60_000.0).round(),
						if o > 0 { "after" } else { "before" },
						clock.clock(at)
					),
				)
			}
			None => {
				(
					Grade::Breaks,
					format!(
						"The sun never casts shadows along {bearing_deg:.0}° here within 12 hours of the claim."
					),
				)
			}
		};
		checks.push(Check {
			id: format!("shadow:{}", t.id),
			kind: CheckKind::Shadow,
			claims: vec![t.id.clone()],
			grade,
			finding,
			measurements: measurements([
				(
					"offset",
					offset.map_or(f64::INFINITY, |o| o as f64 / 1000.0),
					"s",
				),
				("expectedBearing", expected, "deg"),
				("measuredBearing", *bearing_deg, "deg"),
			]),
			assumptions: vec!["Shadows are cast by vertical objects on level ground.".to_owned()],
		});
	}
}

fn fire_checks(tested: &[Tested], world: &World, clock: &Clock, checks: &mut Vec<Check>) {
	for t in tested {
		let kind = match &t.assertion {
			Assertion::Start { .. } => CheckKind::SatelliteStart,
			Assertion::Area { .. } => CheckKind::SatelliteArea,
			Assertion::Proximity { .. } => CheckKind::SatelliteProximity,
			_ => continue,
		};
		let found = match (&world.fire, &t.assertion) {
			(None, _) => {
				fire::FireFinding {
					grade: Grade::Unverifiable,
					finding: "This case has no satellite record to test it against.".to_owned(),
					measurements: Vec::new(),
				}
			}
			(Some(record), Assertion::Start { place, time, .. }) => {
				fire::check_start(record, place.position, time.at, |ms| clock.moment(ms))
			}
			(Some(record), Assertion::Area { area_km2, time, .. }) => {
				fire::check_area(record, *area_km2, time.at)
			}
			(
				Some(record),
				Assertion::Proximity {
					place,
					distance_m,
					time,
					..
				},
			) => fire::check_proximity(record, place.position, *distance_m, time.at),
			_ => continue,
		};
		checks.push(Check {
			id: format!("satellite:{}", t.id),
			kind,
			claims: vec![t.id.clone()],
			grade: found.grade,
			finding: found.finding,
			measurements: measurements(found.measurements),
			assumptions: vec![
				"Satellite pass times are estimated to ±1 hour.".to_owned(),
				format!(
					"Satellites resolve nothing finer than one {:.0} m pixel.",
					fire::PIXEL_M
				),
			],
		});
	}
}

/// Periods inside the case window that no claim or sensor pass observed.
pub fn blind_spots(case: &Case, world: &World) -> Vec<BlindSpot> {
	let passes: BTreeSet<i64> = world
		.fire
		.as_ref()
		.map(FireRecord::passes)
		.unwrap_or_default()
		.into_iter()
		.collect();
	let mut instants: BTreeSet<i64> = passes.clone();
	for claim in &case.claims {
		match &claim.assertion {
			Assertion::Presence { time, .. }
			| Assertion::Start { time, .. }
			| Assertion::Area { time, .. }
			| Assertion::Proximity { time, .. } => {
				instants.insert(time.at);
			}
			Assertion::ShadowBearing { claimed_time, .. } => {
				instants.insert(claimed_time.at);
			}
			Assertion::FlashToBang { .. } => {}
		}
	}
	let inside: Vec<i64> = instants
		.into_iter()
		.filter(|&t| t >= case.window.start && t <= case.window.end)
		.collect();
	inside
		.windows(2)
		.filter(|pair| pair[1] - pair[0] >= MIN_BLIND_SPOT_MS)
		.map(|pair| {
			BlindSpot {
				range: TimeRange {
					start: pair[0],
					end: pair[1],
				},
				note: if passes.contains(&pair[0]) && passes.contains(&pair[1]) {
					"Between satellite passes: where the fire went in this gap is unknown."
						.to_owned()
				} else {
					"No observation in this gap: claims inside it cannot be tested.".to_owned()
				},
			}
		})
		.collect()
}

/// Ranks accounts by how much evidence contradicts them: fewest breaks, then fewest strains.
///
/// # Errors
///
/// When any account cannot be evaluated.
pub fn compare(
	case: &Case,
	accounts: &[Account],
	world: &World,
) -> Result<Comparison, EvaluateError> {
	let mut ranking = Vec::with_capacity(accounts.len());
	for account in accounts {
		let verdict = evaluate(case, account, world)?.verdict;
		let mut counts = BTreeMap::new();
		for check in &verdict.checks {
			*counts.entry(check.grade).or_insert(0) += 1;
		}
		ranking.push(RankedAccount {
			account_id: account.id.clone(),
			title: account.title.clone(),
			grade: verdict.grade,
			counts,
		});
	}
	let count = |row: &RankedAccount, grade: Grade| row.counts.get(&grade).copied().unwrap_or(0);
	ranking.sort_by(|a, b| {
		count(a, Grade::Breaks)
			.cmp(&count(b, Grade::Breaks))
			.then(count(a, Grade::Strained).cmp(&count(b, Grade::Strained)))
			.then(count(a, Grade::Unverifiable).cmp(&count(b, Grade::Unverifiable)))
			.then(a.account_id.cmp(&b.account_id))
	});
	Ok(Comparison {
		case_id: case.id.clone(),
		ranking,
	})
}
