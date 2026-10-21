//! Builds a reenactment [`SceneSpec`] from an evaluation, so a video can only show what the
//! simulation contains.

use crate::evaluate::Evaluation;
use crate::geo::distance;
use crate::model::Account;
use crate::model::Actor;
use crate::model::Assertion;
use crate::model::CONTRACT_VERSION;
use crate::model::CameraKey;
use crate::model::Caption;
use crate::model::Case;
use crate::model::Grade;
use crate::model::Keyframe;
use crate::model::LngLat;
use crate::model::Marker;
use crate::model::REENACTMENT_WATERMARK;
use crate::model::SceneSpec;
use crate::model::Stage;
use crate::model::TimeRange;
use crate::model::VerdictCard;
use crate::text::Clock;

/// Seconds each caption stays on screen.
const CAPTION_S: f64 = 5.0;
/// A terrain case's box includes margins around the event; frame a little inside it.
const TERRAIN_FRAMING: f64 = 0.55;
/// Seconds the closing verdict card holds.
const VERDICT_S: f64 = 6.0;

/// Why a scene could not be built.
#[derive(Debug, thiserror::Error)]
pub enum SceneError {
	/// The case has no ground to draw on.
	#[error("case {0} has neither street data nor a satellite record to draw on")]
	NoStage(String),
}

/// A claim the account tells, placed in time.
struct Told<'a> {
	id: &'a str,
	time: i64,
	statement: &'a str,
	place: Option<LngLat>,
}

/// The claims an account accepts, in time order. Flash-to-bang clips have no moment of their own.
fn told<'a>(case: &'a Case, account: &'a Account) -> Vec<Told<'a>> {
	let mut told: Vec<Told<'a>> = account
		.accepts
		.iter()
		.filter_map(|id| case.claims.iter().find(|claim| &claim.id == id))
		.filter_map(|claim| {
			let (time, place) = match &claim.assertion {
				Assertion::Presence { time, place, .. }
				| Assertion::Start { time, place, .. }
				| Assertion::Proximity { time, place, .. } => (time.at, Some(place.position)),
				Assertion::Area { time, .. } => (time.at, None),
				Assertion::ShadowBearing {
					claimed_time,
					place,
					..
				} => (claimed_time.at, Some(*place)),
				Assertion::FlashToBang { .. } => return None,
			};
			Some(Told {
				id: &claim.id,
				time,
				statement: &claim.statement,
				place,
			})
		})
		.collect();
	told.sort_by_key(|t| t.time);
	told
}

/// One actor per subject: keyframes at each claimed position, the simulated path between them,
/// and the worst grade of its legs.
fn actors(evaluation: &Evaluation) -> Vec<Actor> {
	let mut actors: Vec<Actor> = Vec::new();
	for leg in &evaluation.legs {
		let index = if let Some(index) = actors.iter().position(|a| a.id == leg.subject) {
			index
		} else {
			let start = leg.path.first().copied().unwrap_or(LngLat(0.0, 0.0));
			actors.push(Actor {
				id: leg.subject.clone(),
				label: format!("{} (role)", leg.subject),
				keyframes: vec![Keyframe {
					at: leg.from_time,
					position: start,
					grade: None,
				}],
				path: Vec::new(),
				grade: Grade::Holds,
			});
			actors.len() - 1
		};
		let actor = &mut actors[index];
		if let Some(&end) = leg.path.last() {
			actor.keyframes.push(Keyframe {
				at: leg.to_time,
				position: end,
				grade: Some(leg.grade),
			});
		}
		actor.path.extend(leg.path.iter().copied());
		if leg.grade.severity() > actor.grade.severity() {
			actor.grade = leg.grade;
		}
	}
	actors
}

/// The closing card: a one-line count, then the decisive findings (failures first) as reasons.
fn verdict_card(evaluation: &Evaluation, from_s: f64) -> VerdictCard {
	let verdict = &evaluation.verdict;
	let total = verdict.checks.len();
	let count = |grade: Grade| verdict.checks.iter().filter(|c| c.grade == grade).count();
	let headline = match verdict.grade {
		Grade::Breaks => format!("{} of {total} checks rule it out", count(Grade::Breaks)),
		Grade::Strained => {
			format!(
				"{} of {total} checks hold only at a stretch",
				count(Grade::Strained)
			)
		}
		Grade::Holds => format!("All {total} checks hold: nothing tested contradicts it"),
		Grade::Unverifiable => "Nothing observed can test it".to_owned(),
	};
	let reasons = verdict
		.checks
		.iter()
		.filter(|check| matches!(check.grade, Grade::Breaks | Grade::Strained))
		.chain(
			verdict
				.checks
				.iter()
				.filter(|check| check.grade == Grade::Holds),
		)
		.take(3)
		.map(|check| check.finding.clone())
		.collect();
	VerdictCard {
		from_s,
		grade: verdict.grade,
		headline,
		reasons,
		assumptions: verdict.assumptions.iter().take(4).cloned().collect(),
	}
}

/// The ground to draw on: streets when the case has them, else the incident terrain.
fn stage_for(case: &Case) -> Result<Stage, SceneError> {
	if let Some(streets) = &case.world.streets {
		Ok(Stage::Streets {
			streets: streets.clone(),
		})
	} else if let Some(incident) = &case.world.incident {
		Ok(Stage::Terrain {
			incident: incident.clone(),
		})
	} else {
		Err(SceneError::NoStage(case.id.clone()))
	}
}

/// Points the camera must frame, and how tightly. Terrain events (a fire) happen across the
/// whole area, not just at the claims.
fn framing(case: &Case, stage: &Stage, markers: &[Marker], actors: &[Actor]) -> (Vec<LngLat>, f64) {
	let mut points: Vec<LngLat> = markers
		.iter()
		.map(|m| m.position)
		.chain(actors.iter().flat_map(|a| a.path.iter().copied()))
		.collect();
	if let Stage::Terrain { .. } = stage {
		let crate::model::Bbox(west, south, east, north) = case.bbox;
		points.extend([LngLat(west, south), LngLat(east, north)]);
		(points, TERRAIN_FRAMING)
	} else {
		(points, 1.0)
	}
}

/// A 1080p, 30 fps reenactment of `account`, paced by its claims.
///
/// # Errors
///
/// When the case has no stage to draw on.
pub fn build_scene(
	case: &Case,
	account: &Account,
	evaluation: &Evaluation,
) -> Result<SceneSpec, SceneError> {
	let stage = stage_for(case)?;
	let clock = Clock::new(&case.time_zone);
	let told = told(case, account);

	let window = match (told.first(), told.last()) {
		(Some(first), Some(last)) if last.time > first.time => {
			let pad = (last.time - first.time) / 20;
			TimeRange {
				start: first.time - pad,
				end: last.time + pad,
			}
		}
		_ => case.window,
	};
	let story_s = (told.len() as f64 * CAPTION_S).max(12.0);
	let duration_s = story_s + VERDICT_S;
	let to_video_s = |time: i64| {
		let span = (window.end - window.start).max(1) as f64;
		((time - window.start) as f64 / span * story_s).clamp(0.0, story_s)
	};
	let grade_of = |claim_id: &str| {
		evaluation
			.verdict
			.checks
			.iter()
			.filter(|check| check.claims.iter().any(|c| c == claim_id))
			.map(|check| check.grade)
			.max_by_key(|grade| grade.severity())
	};

	let markers: Vec<Marker> = told
		.iter()
		.filter_map(|t| {
			t.place.map(|position| {
				Marker {
					id: t.id.to_owned(),
					label: t.statement.to_owned(),
					position,
					from: t.time,
					grade: grade_of(t.id),
				}
			})
		})
		.collect();
	let actors = actors(evaluation);
	let starts: Vec<f64> = told
		.iter()
		.enumerate()
		.map(|(i, t)| to_video_s(t.time).min(story_s - 1.0).max(i as f64 * 0.5))
		.collect();
	// Each caption holds until the next begins, so the story never goes silent.
	let captions = told
		.iter()
		.zip(&starts)
		.enumerate()
		.map(|(i, (t, &from_s))| {
			Caption {
				from_s,
				to_s: starts
					.get(i + 1)
					.copied()
					.unwrap_or(story_s)
					.max(from_s + 1.0)
					.min(story_s),
				text: format!("{} · {}", clock.moment(t.time), t.statement),
			}
		})
		.collect();
	let (points, scale) = framing(case, &stage, &markers, &actors);

	Ok(SceneSpec {
		contract: CONTRACT_VERSION.to_owned(),
		case_id: case.id.clone(),
		account_id: account.id.clone(),
		title: account.title.clone(),
		watermark: REENACTMENT_WATERMARK.to_owned(),
		stage,
		window,
		time_zone: case.time_zone.clone(),
		duration_s,
		fps: 30,
		size: (1920, 1080),
		camera: camera_path(&points, story_s, duration_s, scale),
		actors,
		markers,
		captions,
		verdict: verdict_card(evaluation, story_s),
	})
}

/// A slow orbit framing every point: establish, push in, pull back for the verdict.
fn camera_path(points: &[LngLat], story_s: f64, duration_s: f64, scale: f64) -> Vec<CameraKey> {
	let (Some(min_lng), Some(max_lng)) = (
		points.iter().map(|p| p.lng()).min_by(f64::total_cmp),
		points.iter().map(|p| p.lng()).max_by(f64::total_cmp),
	) else {
		return Vec::new();
	};
	let min_lat = points.iter().map(|p| p.lat()).fold(f64::INFINITY, f64::min);
	let max_lat = points
		.iter()
		.map(|p| p.lat())
		.fold(f64::NEG_INFINITY, f64::max);
	let centre = LngLat(
		f64::midpoint(min_lng, max_lng),
		f64::midpoint(min_lat, max_lat),
	);
	let span = distance(LngLat(min_lng, min_lat), LngLat(max_lng, max_lat)).max(500.0) * scale;
	vec![
		CameraKey {
			at_s: 0.0,
			target: centre,
			distance_m: span * 1.6,
			bearing_deg: -25.0,
			tilt_deg: 40.0,
		},
		CameraKey {
			at_s: story_s * 0.5,
			target: centre,
			distance_m: span * 1.0,
			bearing_deg: 5.0,
			tilt_deg: 55.0,
		},
		CameraKey {
			at_s: story_s,
			target: centre,
			distance_m: span * 1.2,
			bearing_deg: 25.0,
			tilt_deg: 50.0,
		},
		CameraKey {
			at_s: duration_s,
			target: centre,
			distance_m: span * 1.5,
			bearing_deg: 35.0,
			tilt_deg: 35.0,
		},
	]
}
