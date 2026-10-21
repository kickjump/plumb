//! The Rust engine must reproduce the TypeScript engine's results on the bundled cases.
//! `tests/golden.json` is written by `node scripts/golden.ts` from the TypeScript engine.

use std::path::Path;
use std::path::PathBuf;

use plumb_core::World;
use plumb_core::compare;
use plumb_core::evaluate;
use plumb_core::model::Account;
use plumb_core::model::Assertion;
use plumb_core::model::Case;
use plumb_core::model::Check;
use plumb_core::model::CheckKind;
use plumb_core::model::Grade;
use plumb_core::model::Mode;
use serde_json::Value;

fn repo() -> PathBuf {
	Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn load(id: &str) -> (Case, World) {
	let dir = repo().join("cases").join(id);
	let case: Case =
		serde_json::from_str(&std::fs::read_to_string(dir.join("case.json")).unwrap()).unwrap();
	let world = World::load(&case, |path| {
		std::fs::read_to_string(dir.join(path)).map_err(|e| e.to_string())
	})
	.unwrap();
	(case, world)
}

fn account(id: &str, name: &str) -> Account {
	let path = repo()
		.join("cases")
		.join(id)
		.join("accounts")
		.join(format!("{name}.json"));
	serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn golden() -> Value {
	serde_json::from_str(
		&std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden.json"))
			.unwrap(),
	)
	.unwrap()
}

fn measured(check: &Check, name: &str) -> f64 {
	check
		.measurements
		.get(name)
		.unwrap_or_else(|| panic!("{} has no {name}", check.id))
		.value
}

fn close(actual: f64, expected: f64, what: &str) {
	let tolerance = 1e-6 * expected.abs().max(1.0);
	assert!(
		(actual - expected).abs() <= tolerance,
		"{what}: rust {actual} vs typescript {expected}"
	);
}

fn grade_for_tension(tension: &str) -> Grade {
	match tension {
		"broken" => Grade::Breaks,
		"strained" => Grade::Strained,
		_ => Grade::Holds,
	}
}

fn check_street_run(name: &str, run: &Value) {
	let (case, world) = load("binnenrotte");
	let verdict = evaluate(&case, &account("binnenrotte", name), &world)
		.unwrap()
		.verdict;
	let movement: Vec<&Check> = verdict
		.checks
		.iter()
		.filter(|c| c.kind == CheckKind::Movement)
		.collect();
	let legs = run["legs"].as_array().unwrap();
	assert_eq!(movement.len(), legs.len(), "{name}: leg count");
	for (check, leg) in movement.iter().zip(legs) {
		let id = format!(
			"movement:{}->{}",
			leg["from"].as_str().unwrap(),
			leg["to"].as_str().unwrap()
		);
		assert_eq!(check.id, id);
		close(
			measured(check, "routeLength"),
			leg["routeLength"].as_f64().unwrap(),
			&format!("{id} route"),
		);
		close(
			measured(check, "effectiveLength"),
			leg["effectiveLength"].as_f64().unwrap(),
			&format!("{id} effective"),
		);
		close(
			measured(check, "available"),
			leg["available"].as_f64().unwrap(),
			&format!("{id} available"),
		);
		close(
			measured(check, "ratio"),
			leg["ratio"].as_f64().unwrap(),
			&format!("{id} ratio"),
		);
		assert_eq!(
			check.grade,
			grade_for_tension(leg["tension"].as_str().unwrap()),
			"{id} grade"
		);
	}
	for sound in run["sounds"].as_array().unwrap() {
		let id = format!("sound:{}", sound["id"].as_str().unwrap());
		let check = verdict.checks.iter().find(|c| c.id == id).unwrap();
		close(
			measured(check, "ringRadius"),
			sound["radius"].as_f64().unwrap(),
			&id,
		);
		close(
			measured(check, "distanceToSite"),
			sound["distanceToSite"].as_f64().unwrap(),
			&id,
		);
		assert_eq!(
			check.grade == Grade::Holds,
			sound["consistent"].as_bool().unwrap(),
			"{id} grade"
		);
	}
	let ring = verdict
		.checks
		.iter()
		.find(|c| c.id.starts_with("sound:ring-fix"))
		.unwrap();
	close(
		measured(ring, "missDistance"),
		run["ringMiss"].as_f64().unwrap(),
		"ring miss",
	);
	assert_eq!(ring.grade, Grade::Holds);
}

#[test]
fn binnenrotte_matches_typescript() {
	let golden = golden();
	check_street_run("viral", &golden["binnenrotte"]["viral"]);
	check_street_run("police", &golden["binnenrotte"]["police"]);

	// Only the viral account accepts the shadow clip.
	let (case, world) = load("binnenrotte");
	let viral = evaluate(&case, &account("binnenrotte", "viral"), &world)
		.unwrap()
		.verdict;
	let shadow = viral
		.checks
		.iter()
		.find(|c| c.kind == CheckKind::Shadow)
		.unwrap();
	let expected = &golden["binnenrotte"]["viral"]["shadows"][0];
	close(
		measured(shadow, "offset") * 1000.0,
		expected["offsetMs"].as_f64().unwrap(),
		"shadow offset",
	);
	assert_eq!(shadow.grade, Grade::Breaks);
	assert_eq!(viral.grade, Grade::Breaks);
}

#[test]
fn bobcat_matches_typescript() {
	let golden = golden();
	let (case, world) = load("bobcat");
	let verdict = evaluate(&case, &account("bobcat", "reported"), &world)
		.unwrap()
		.verdict;
	for (claim, expected) in golden["bobcat"].as_object().unwrap() {
		let check = verdict
			.checks
			.iter()
			.find(|c| c.claims.contains(claim))
			.unwrap_or_else(|| panic!("no check for {claim}"));
		let expected = match expected.as_str().unwrap() {
			"consistent" => Grade::Holds,
			"strained" => Grade::Strained,
			"inconsistent" => Grade::Breaks,
			_ => Grade::Unverifiable,
		};
		assert_eq!(check.grade, expected, "{claim}: {}", check.finding);
	}
	assert_eq!(verdict.grade, Grade::Strained);
	assert!(
		verdict
			.blind_spots
			.iter()
			.any(|spot| spot.note.starts_with("Between satellite passes")),
		"satellite gaps are blind spots"
	);
}

#[test]
fn the_police_account_holds_only_by_metro() {
	let (case, world) = load("binnenrotte");
	let police = account("binnenrotte", "police");
	assert_eq!(
		evaluate(&case, &police, &world).unwrap().verdict.grade,
		Grade::Holds
	);

	// Same story, but the suspect ran to Centraal.
	let centraal = case.claims.iter().find(|c| c.id == "centraal").unwrap();
	let Assertion::Presence {
		subject,
		place,
		time,
		..
	} = centraal.assertion.clone()
	else {
		panic!("presence")
	};
	let on_foot = Account {
		id: "on-foot".to_owned(),
		accepts: police
			.accepts
			.iter()
			.filter(|id| *id != "centraal")
			.cloned()
			.collect(),
		hypotheses: vec![Assertion::Presence {
			subject,
			place,
			time,
			arrival: Mode::Foot,
		}],
		..police.clone()
	};
	let verdict = evaluate(&case, &on_foot, &world).unwrap().verdict;
	assert_eq!(verdict.grade, Grade::Breaks, "{}", verdict.headline);
}

#[test]
fn comparison_ranks_the_police_account_first() {
	let (case, world) = load("binnenrotte");
	let comparison = compare(
		&case,
		&[
			account("binnenrotte", "viral"),
			account("binnenrotte", "police"),
		],
		&world,
	)
	.unwrap();
	assert_eq!(comparison.ranking[0].account_id, "police");
	assert_eq!(comparison.ranking[1].grade, Grade::Breaks);
}

#[test]
fn rejects_unknown_claims_and_wrong_cases() {
	let (case, world) = load("binnenrotte");
	let mut broken = account("binnenrotte", "police");
	broken.accepts.push("nope".to_owned());
	assert!(evaluate(&case, &broken, &world).is_err());
	let fire = account("bobcat", "reported");
	assert!(evaluate(&case, &fire, &world).is_err());
}

#[test]
fn scenes_only_contain_what_was_simulated() {
	let (case, world) = load("binnenrotte");
	let viral = account("binnenrotte", "viral");
	let evaluation = evaluate(&case, &viral, &world).unwrap();
	let scene = plumb_core::build_scene(&case, &viral, &evaluation).unwrap();
	assert_eq!(scene.watermark, plumb_core::model::REENACTMENT_WATERMARK);
	assert_eq!(scene.actors.len(), 1);
	assert_eq!(scene.actors[0].grade, Grade::Breaks);
	assert_eq!(scene.actors[0].keyframes.len(), 4);
	assert_eq!(scene.verdict.grade, Grade::Breaks);
	assert!(scene.camera.len() >= 2);
	assert!(scene.captions.iter().all(|c| c.to_s <= scene.duration_s));
}
