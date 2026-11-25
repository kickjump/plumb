//! End-to-end tests for the `plumb` CLI commands against the harbour-sound fixture,
//! every instrument in the engine catalogue, and a local mock RPC server.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Command;

use plumb_cli::ops;
use plumb_cli::ops::BreakPointOutput;
use plumb_cli::ops::BundledCasesOutput;
use plumb_cli::ops::CaseSchemaOutput;
use plumb_cli::ops::CaseSkeletonOutput;
use plumb_cli::ops::CreateCaseSkeletonInput;
use plumb_cli::ops::DescribeInstrumentOutput;
use plumb_cli::ops::EvaluateCaseOutput;
use plumb_cli::ops::EvaluateOutput;
use plumb_cli::ops::InstrumentListOutput;
use plumb_cli::ops::RobustnessOutput;
use plumb_cli::ops::ValidateCaseOutput;
use plumb_engine::Verdict;
use plumb_engine::catalogue;
use plumb_shared::case::CaseDocument;
use plumb_shared::case::ClaimCheck;
use plumb_shared::records::CaseDetail;
use plumb_shared::records::CaseSummary;
use plumb_shared::records::Page;
use plumb_shared::records::VerdictCounts;
use tokio::io::AsyncReadExt as _;
use tokio::io::AsyncWriteExt as _;
use tokio::net::TcpListener;

fn bin() -> Command {
	let mut cmd = Command::new(env!("CARGO_BIN_EXE_plumb"));
	cmd.env_remove("PLUMB_SERVER_URL");
	cmd.env_remove("PLUMB_SERVER_TOKEN");
	cmd
}

fn fixture_path() -> PathBuf {
	PathBuf::from(env!("CARGO_MANIFEST_DIR"))
		.join("../../plumb_shared/tests/fixtures/harbour-sound.json")
}

fn schema_snapshot_path() -> PathBuf {
	PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../plumb_shared/tests/case.schema.json")
}

fn sound_inputs() -> String {
	serde_json::json!({
		"distance": 3000, "delay": 8.7, "air_temperature": 288.15, "wind_along_path": 0,
		"delay_timing_tolerance": 0.1, "speed_uncertainty": 0.03, "bearing_to_source": 0,
		"observer_latitude": 0, "observer_longitude": 0,
	})
	.to_string()
}

#[test]
fn fixed_input_robustness_uses_the_same_explanation_on_the_cli() {
	let output = bin()
		.args([
			"check",
			"robustness",
			"sound.arrival",
			"--inputs-json",
			&sound_inputs(),
			"--samples",
			"10",
		])
		.output()
		.unwrap();
	assert!(output.status.success());
	let text = String::from_utf8(output.stdout).unwrap();
	assert!(text.contains("No inputs varied. This run says nothing about robustness."));
	assert!(!text.contains("Share holding"), "{text}");
}

#[test]
fn robustness_explains_assumptions_when_the_starting_combination_cannot_be_evaluated() {
	let output = bin()
		.args([
			"check",
			"robustness",
			"sound.arrival",
			"--inputs-json",
			&sound_inputs(),
			"-i",
			"distance=0",
			"-i",
			"delay=0",
			"--range",
			"distance=100,200,300",
			"--samples",
			"3",
			"--json",
		])
		.output()
		.unwrap();
	assert!(
		output.status.success(),
		"{}",
		String::from_utf8_lossy(&output.stderr)
	);
	let result: RobustnessOutput = serde_json::from_slice(&output.stdout).unwrap();
	assert!(result.baseline.baseline_error.is_some());
	assert!(result.baseline.assumptions.iter().any(|assumption| {
		assumption
			.text
			.contains("Model assumptions can differ between combinations")
	}));
	assert_eq!(result.robustness.samples, 3);
}

#[test]
fn instruments_list_and_describe_discover_dynamically() {
	let expected = catalogue();

	let out = bin()
		.args(["instruments", "list", "--json"])
		.output()
		.unwrap();
	assert!(
		out.status.success(),
		"{}",
		String::from_utf8_lossy(&out.stderr)
	);
	let parsed: InstrumentListOutput = serde_json::from_slice(&out.stdout).unwrap();
	assert_eq!(parsed.instruments.len(), expected.len());
	for (got, want) in parsed.instruments.iter().zip(&expected) {
		assert_eq!(got.id, want.id);
		assert_eq!(got.question, want.question);
		assert_eq!(got.limits, want.limits);
	}

	let first_id = expected[0].id.as_str();
	let desc = bin()
		.args(["instruments", "describe", first_id, "--json"])
		.output()
		.unwrap();
	assert!(
		desc.status.success(),
		"{}",
		String::from_utf8_lossy(&desc.stderr)
	);
	let detail: DescribeInstrumentOutput = serde_json::from_slice(&desc.stdout).unwrap();
	assert_eq!(detail.spec.id, expected[0].id);
	assert_eq!(detail.spec.inputs.len(), expected[0].inputs.len());
	assert_eq!(detail.spec.limits, expected[0].limits);
}

#[test]
fn check_evaluate_break_point_and_robustness_carry_honest_outputs() {
	let args = [
		vec!["evaluate"],
		vec![
			"break-point",
			"--key",
			"delay",
			"--plausible",
			"8,8.7,9",
			"--goal",
			"any_change",
		],
		vec![
			"robustness",
			"--samples",
			"50",
			"--range",
			"air_temperature=270,288.15,300",
		],
	];
	let inputs = sound_inputs();
	for args in args {
		let mut check = bin();
		check
			.arg("check")
			.args(&args)
			.args(["sound.arrival", "--inputs-json", &inputs]);
		let text = check.output().unwrap();
		assert!(
			text.status.success(),
			"{}",
			String::from_utf8_lossy(&text.stderr)
		);
		let text = String::from_utf8(text.stdout).unwrap();
		assert!(text.contains("distance = 3000"));
		assert!(text.contains("Assumptions:"));
		assert!(text.contains("Model limits:"));

		let json = check.arg("--json").output().unwrap();
		assert!(json.status.success());
		let value: serde_json::Value = serde_json::from_slice(&json.stdout).unwrap();
		assert_eq!(value["inputs"]["distance"], 3000.0);
		assert_eq!(value["defaulted"], serde_json::json!([]));
		assert_eq!(value["example"], false);
		assert_ne!(value["assumptions"].as_array().unwrap().len(), 0);

		match args[0] {
			"evaluate" => {
				let output: EvaluateOutput = serde_json::from_value(value).unwrap();
				assert_eq!(output.finding.verdict, Verdict::Holds);
			}
			"break-point" => {
				let output: BreakPointOutput = serde_json::from_value(value).unwrap();
				assert!(output.break_point.nearest.is_some());
			}
			"robustness" => {
				let output: RobustnessOutput = serde_json::from_value(value).unwrap();
				assert_eq!(output.robustness.samples, 50);
				assert!(
					output
						.robustness
						.meaning
						.contains("not the probability that the event happened")
				);
				assert!(text.contains("270 .. 288.15 .. 300"));
			}
			_ => unreachable!(),
		}
	}
}

#[test]
fn break_point_requires_a_range_and_a_breaks_verdict_is_success() {
	let inputs = sound_inputs();
	let break_without_range = bin()
		.args([
			"check",
			"break-point",
			"sound.arrival",
			"--key",
			"delay",
			"--inputs-json",
			&inputs,
			"--json",
		])
		.output()
		.unwrap();
	assert_eq!(break_without_range.status.code(), Some(1));
	let value: serde_json::Value = serde_json::from_slice(&break_without_range.stdout).unwrap();
	assert_eq!(value["error"]["field"], "plausible");

	let breaks = bin()
		.args([
			"check",
			"evaluate",
			"sound.arrival",
			"--inputs-json",
			&inputs,
			"-i",
			"delay=100",
			"--json",
		])
		.output()
		.unwrap();
	assert_eq!(breaks.status.code(), Some(0));
	let value: serde_json::Value = serde_json::from_slice(&breaks.stdout).unwrap();
	assert_eq!(value["verdict"], "breaks");
}

#[test]
fn check_commands_require_inputs_and_label_requested_examples() {
	for args in [
		vec!["evaluate"],
		vec!["break-point", "--key", "delay"],
		vec!["robustness", "--samples", "1"],
	] {
		let mut check = bin();
		check.arg("check").args(args).arg("sound.arrival");
		let missing = check.output().unwrap();
		assert_eq!(missing.status.code(), Some(1));
		assert_eq!(missing.stdout, [] as [u8; 0]);
		assert!(String::from_utf8_lossy(&missing.stderr).contains("distance"));
		let example = check.arg("--example").output().unwrap();
		assert!(
			example.status.success(),
			"{}",
			String::from_utf8_lossy(&example.stderr)
		);
		assert!(String::from_utf8_lossy(&example.stdout).starts_with("Instrument example only."));
	}

	let mistyped = bin()
		.args([
			"check",
			"evaluate",
			"sound.arrival",
			"-i",
			"distnace=3000",
			"--json",
		])
		.output()
		.unwrap();
	assert_eq!(mistyped.status.code(), Some(1));
	assert_eq!(mistyped.stderr, [] as [u8; 0]);
	let error: serde_json::Value = serde_json::from_slice(&mistyped.stdout).unwrap();
	assert_eq!(error["error"]["field"], "inputs.distnace");
	assert!(error.get("verdict").is_none());

	let usage = bin()
		.args(["check", "evaluate", "--bad-flag", "--json"])
		.output()
		.unwrap();
	assert_eq!(usage.status.code(), Some(2));
	assert_eq!(usage.stdout, [] as [u8; 0]);
}

#[test]
fn cases_commands_work_against_harbour_sound_fixture_and_invalid_files() {
	let fixture = fixture_path();
	let fixture_str = fixture.to_str().unwrap();

	let val = bin()
		.args(["cases", "validate", fixture_str, "--json"])
		.output()
		.unwrap();
	assert!(
		val.status.success(),
		"{}",
		String::from_utf8_lossy(&val.stderr)
	);
	let val_out: ValidateCaseOutput = serde_json::from_slice(&val.stdout).unwrap();
	assert!(val_out.valid);
	assert_eq!(val_out.slug.as_deref(), Some("harbour-sound"));
	assert_eq!(val_out.claim_count, Some(2));
	assert!(val_out.error.is_none());

	let eval = bin()
		.args(["cases", "evaluate", fixture_str, "--json"])
		.output()
		.unwrap();
	assert!(
		eval.status.success(),
		"{}",
		String::from_utf8_lossy(&eval.stderr)
	);
	let eval_out: EvaluateCaseOutput = serde_json::from_slice(&eval.stdout).unwrap();
	assert_eq!(eval_out.slug, "harbour-sound");
	assert_eq!(eval_out.claims.len(), 2);
	assert_eq!(eval_out.counts.holds, 1);
	assert_eq!(eval_out.counts.cant_tell, 1);
	assert!(
		eval_out.claims[0]
			.finding
			.as_ref()
			.is_some_and(|f| !f.limits.is_empty())
	);

	// Invalid case names the exact failing field and exits non-zero.
	let raw = std::fs::read_to_string(&fixture).unwrap();
	let bad_raw = raw.replace("https://example.test/field-notes", "file:///local.html");
	let tmp_bad =
		std::env::temp_dir().join(format!("plumb-cli-bad-case-{}.json", std::process::id()));
	std::fs::write(&tmp_bad, bad_raw).unwrap();
	let bad_out = bin()
		.args(["cases", "validate", tmp_bad.to_str().unwrap(), "--json"])
		.output()
		.unwrap();
	let _ = std::fs::remove_file(&tmp_bad);
	assert!(!bad_out.status.success());
	let bad_val: ValidateCaseOutput = serde_json::from_slice(&bad_out.stdout).unwrap();
	assert!(!bad_val.valid);
	assert_eq!(
		bad_val.error.as_ref().map(|e| e.field.as_str()),
		Some("sources[0].url")
	);

	// Bundled cases list matches runtime bundled_cases().
	let bundled = bin().args(["cases", "bundled", "--json"]).output().unwrap();
	assert!(bundled.status.success());
	let bundled_out: BundledCasesOutput = serde_json::from_slice(&bundled.stdout).unwrap();
	assert_eq!(
		bundled_out.cases.len(),
		plumb_shared::case::bundled_cases().unwrap().len()
	);
	assert!(
		bundled_out
			.cases
			.iter()
			.any(|case| case.slug == "starship-flight-15")
	);

	// Schema matches the committed snapshot in plumb_shared.
	let schema_cmd = bin().args(["cases", "schema", "--json"]).output().unwrap();
	assert!(schema_cmd.status.success());
	let schema_out: CaseSchemaOutput = serde_json::from_slice(&schema_cmd.stdout).unwrap();
	let snapshot: serde_json::Value =
		serde_json::from_str(&std::fs::read_to_string(schema_snapshot_path()).unwrap()).unwrap();
	assert_eq!(schema_out.schema, snapshot);
}

#[test]
fn case_operations_report_renderer_admission_errors() {
	let mut raw: serde_json::Value =
		serde_json::from_str(&std::fs::read_to_string(fixture_path()).unwrap()).unwrap();
	raw["explainers"][0]["body"] = serde_json::json!(r#"<Progress value="full" />"#);
	let raw = raw.to_string();
	let validation = ops::validate_case(&raw);
	assert!(!validation.valid);
	assert_eq!(validation.error.unwrap().field, "explainers[0].body");
	let error = ops::evaluate_case(&raw).unwrap_err();
	assert!(error.to_string().contains("explainers[0].body"), "{error}");
}

#[test]
fn cases_new_produces_valid_skeleton_for_evidence_and_every_instrument() {
	let tmp_skeleton =
		std::env::temp_dir().join(format!("plumb-cli-skeleton-{}.json", std::process::id()));
	let created = bin()
		.args([
			"cases",
			"new",
			"--slug",
			"draft-harbour",
			"--title",
			"Draft harbour check",
			"--instrument",
			"sound.arrival",
			"--output",
			tmp_skeleton.to_str().unwrap(),
			"--json",
		])
		.output()
		.unwrap();
	assert!(
		created.status.success(),
		"{}",
		String::from_utf8_lossy(&created.stderr)
	);
	let skel_out: CaseSkeletonOutput = serde_json::from_slice(&created.stdout).unwrap();
	assert!(skel_out.draft);
	assert_eq!(skel_out.document.version, 1);
	assert!(!skel_out.document.has_extended_sections());
	let text = bin().args(["cases", "new"]).output().unwrap();
	assert!(String::from_utf8_lossy(&text.stdout).starts_with("Draft skeleton only."));
	assert_eq!(skel_out.document.slug, "draft-harbour");
	let claim = &skel_out.document.claims[0];
	let ClaimCheck::Physics(physics) = &claim.check else {
		panic!("expected a physics claim");
	};
	assert_eq!(claim.source_ids, ["source-1"]);
	assert_eq!(
		physics.assumptions["distance"].source_ids,
		["engine-example"]
	);
	assert!(physics.assumptions["distance"].reported.is_none());
	assert!(
		skel_out
			.document
			.sources
			.iter()
			.any(|source| source.id == "engine-example" && source.url.is_none())
	);

	let overwrite = bin()
		.args(["cases", "new", "--output", tmp_skeleton.to_str().unwrap()])
		.output()
		.unwrap();
	assert_eq!(overwrite.status.code(), Some(1));
	let saved = std::fs::read_to_string(&tmp_skeleton).unwrap();
	assert!(saved.contains("draft-harbour"));

	let validated = bin()
		.args(["cases", "validate", tmp_skeleton.to_str().unwrap()])
		.output()
		.unwrap();
	assert!(
		validated.status.success(),
		"{}",
		String::from_utf8_lossy(&validated.stderr)
	);
	let evaluated = bin()
		.args(["cases", "evaluate", tmp_skeleton.to_str().unwrap()])
		.output()
		.unwrap();
	let _ = std::fs::remove_file(&tmp_skeleton);
	assert!(
		evaluated.status.success(),
		"{}",
		String::from_utf8_lossy(&evaluated.stderr)
	);

	// Every instrument in the catalogue must produce a valid skeleton at run time.
	for spec in catalogue() {
		let built = ops::create_case_skeleton(&CreateCaseSkeletonInput {
			slug: Some("check-instrument".to_owned()),
			title: Some(format!("Draft for {}", spec.id)),
			instrument: Some(spec.id),
			..CreateCaseSkeletonInput::default()
		})
		.unwrap_or_else(|error| panic!("skeleton failed for {}: {error}", spec.id));
		built.document.validate().unwrap();
	}
}

#[test]
fn local_file_inputs_are_regular_and_bounded() {
	let directory = bin()
		.args(["cases", "validate", ".", "--json"])
		.output()
		.unwrap();
	assert_eq!(directory.status.code(), Some(1));
	assert!(String::from_utf8_lossy(&directory.stdout).contains("expected a regular file"));

	let large = std::env::temp_dir().join(format!("plumb-cli-large-{}.json", std::process::id()));
	std::fs::File::create(&large)
		.unwrap()
		.set_len(256 * 1024 + 1)
		.unwrap();
	let result = bin()
		.args(["cases", "evaluate"])
		.arg(&large)
		.output()
		.unwrap();
	std::fs::remove_file(&large).unwrap();
	assert_eq!(result.status.code(), Some(1));
	assert!(String::from_utf8_lossy(&result.stderr).contains("exceeds 256 KiB"));
}

#[cfg(unix)]
#[tokio::test]
async fn named_pipe_is_rejected_without_waiting_for_a_writer() {
	let fifo = std::env::temp_dir().join(format!("plumb-cli-fifo-{}", std::process::id()));
	assert!(
		Command::new("mkfifo")
			.arg(&fifo)
			.status()
			.unwrap()
			.success()
	);
	let mut command = tokio::process::Command::from(bin());
	command
		.kill_on_drop(true)
		.args(["cases", "validate"])
		.arg(&fifo);
	let output = tokio::time::timeout(std::time::Duration::from_secs(3), command.output()).await;
	std::fs::remove_file(&fifo).unwrap();
	let output = output
		.expect("validation must not block on a pipe")
		.unwrap();
	assert_eq!(output.status.code(), Some(1));
	assert!(String::from_utf8_lossy(&output.stderr).contains("expected a regular file"));
}

#[test]
fn offline_commands_ignore_invalid_server_configuration_and_hide_values_in_help() {
	let output = bin()
		.args(["instruments", "list"])
		.env("PLUMB_SERVER_URL", "localhost:3000")
		.output()
		.unwrap();
	assert!(output.status.success());
	let help = bin()
		.arg("--help")
		.env(
			"PLUMB_SERVER_URL",
			"https://example.test/?secret=do-not-display",
		)
		.output()
		.unwrap();
	assert!(help.status.success());
	assert!(!String::from_utf8_lossy(&help.stdout).contains("do-not-display"));
}

#[test]
fn server_commands_refuse_when_unconfigured() {
	let out = bin().args(["server", "list-cases"]).output().unwrap();
	assert!(!out.status.success());
	let stderr = String::from_utf8(out.stderr).unwrap();
	assert!(stderr.contains("PLUMB_SERVER_URL"));
}

fn fixture_server_payloads() -> (Page<CaseSummary>, CaseDetail) {
	let raw = std::fs::read_to_string(fixture_path()).unwrap();
	let document = CaseDocument::from_json(&raw).unwrap();
	let mut findings = BTreeMap::new();
	let mut verdicts = VerdictCounts::default();
	for claim in &document.claims {
		match &claim.check {
			ClaimCheck::Physics(check) => {
				let f = check.finding().unwrap();
				verdicts.add(f.verdict);
				findings.insert(claim.id.clone(), f);
			}
			ClaimCheck::Evidence(_) => verdicts.add(Verdict::CantTell),
		}
	}

	let page = Page {
		items: vec![CaseSummary {
			slug: document.slug.clone(),
			title: document.title.clone(),
			summary: document.summary.clone(),
			place: document.place.clone(),
			time: document.time,
			illustrative: document.illustrative,
			public: true,
			verdicts,
		}],
		next_offset: None,
	};
	let detail = CaseDetail {
		document,
		public: true,
		findings,
	};
	(page, detail)
}

#[tokio::test]
async fn server_commands_call_configured_rpc_with_env_bearer_token() {
	let (page, detail) = fixture_server_payloads();

	let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
	let addr = listener.local_addr().unwrap();
	let page_json = serde_json::to_string(&page).unwrap();
	let detail_json = serde_json::to_string(&detail).unwrap();

	let server_task = tokio::spawn(async move {
		for _ in 0..2 {
			let (mut stream, _) = listener.accept().await.unwrap();
			let mut buf = vec![0_u8; 8192];
			let n = stream.read(&mut buf).await.unwrap();
			let req = String::from_utf8_lossy(&buf[..n]);
			assert!(
				req.contains("authorization: Bearer test-secret-token")
					|| req.contains("Authorization: Bearer test-secret-token"),
				"missing bearer token header in:\n{req}"
			);
			let body = if req.starts_with("POST /rpc/list_public_cases ") {
				&page_json
			} else if req.starts_with("POST /rpc/get_case ") {
				&detail_json
			} else {
				panic!("unexpected request:\n{req}");
			};
			let response = format!(
				"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
				body.len(),
				body
			);
			stream.write_all(response.as_bytes()).await.unwrap();
		}
	});

	let url = format!("http://{addr}");

	let list_out = tokio::task::spawn_blocking({
		let url = url.clone();
		move || {
			bin()
				.args(["--server", &url, "server", "list-cases", "--json"])
				.env("PLUMB_SERVER_TOKEN", "test-secret-token")
				.output()
				.unwrap()
		}
	})
	.await
	.unwrap();
	assert!(
		list_out.status.success(),
		"{}",
		String::from_utf8_lossy(&list_out.stderr)
	);
	let got_page: Page<CaseSummary> = serde_json::from_slice(&list_out.stdout).unwrap();
	assert_eq!(got_page, page);

	let get_out = tokio::task::spawn_blocking(move || {
		bin()
			.args([
				"--server",
				&url,
				"server",
				"get-case",
				"harbour-sound",
				"--json",
			])
			.env("PLUMB_SERVER_TOKEN", "test-secret-token")
			.output()
			.unwrap()
	})
	.await
	.unwrap();
	assert!(
		get_out.status.success(),
		"{}",
		String::from_utf8_lossy(&get_out.stderr)
	);
	let got_detail: CaseDetail = serde_json::from_slice(&get_out.stdout).unwrap();
	assert_eq!(got_detail, detail);

	server_task.await.unwrap();
}
