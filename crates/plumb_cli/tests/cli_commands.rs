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
use plumb_cli::ops::InstrumentListOutput;
use plumb_cli::ops::RobustnessOutput;
use plumb_cli::ops::ValidateCaseOutput;
use plumb_engine::Finding;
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
	let eval = bin()
		.args([
			"check",
			"evaluate",
			"sound.arrival",
			"-i",
			"distance=3000",
			"-i",
			"delay=8.7",
			"-i",
			"air_temperature=288.15",
			"--json",
		])
		.output()
		.unwrap();
	assert!(
		eval.status.success(),
		"{}",
		String::from_utf8_lossy(&eval.stderr)
	);
	let finding: Finding = serde_json::from_slice(&eval.stdout).unwrap();
	assert_eq!(finding.verdict, Verdict::Holds);
	assert_ne!(finding.assumptions.len(), 0);
	assert_ne!(finding.limits.len(), 0);

	let eval_text = bin()
		.args([
			"check",
			"evaluate",
			"sound.arrival",
			"-i",
			"distance=3000",
			"-i",
			"delay=8.7",
		])
		.output()
		.unwrap();
	assert!(eval_text.status.success());
	let text = String::from_utf8(eval_text.stdout).unwrap();
	assert!(text.contains("Assumptions:"));
	assert!(text.contains("Model limits:"));

	let bp = bin()
		.args([
			"check",
			"break-point",
			"sound.arrival",
			"--key",
			"delay",
			"-i",
			"distance=3000",
			"-i",
			"delay=8.7",
			"--json",
		])
		.output()
		.unwrap();
	assert!(
		bp.status.success(),
		"{}",
		String::from_utf8_lossy(&bp.stderr)
	);
	let bp_out: BreakPointOutput = serde_json::from_slice(&bp.stdout).unwrap();
	assert_eq!(bp_out.break_point.key, "delay");
	assert!(bp_out.break_point.nearest.is_some());
	assert_ne!(bp_out.assumptions.len(), 0);
	assert_ne!(bp_out.limits.len(), 0);

	let rob = bin()
		.args([
			"check",
			"robustness",
			"sound.arrival",
			"-i",
			"distance=3000",
			"-i",
			"delay=8.7",
			"--samples",
			"50",
			"--seed",
			"7",
			"--json",
		])
		.output()
		.unwrap();
	assert!(
		rob.status.success(),
		"{}",
		String::from_utf8_lossy(&rob.stderr)
	);
	let rob_out: RobustnessOutput = serde_json::from_slice(&rob.stdout).unwrap();
	assert_eq!(rob_out.robustness.samples, 50);
	assert!(
		rob_out
			.robustness
			.meaning
			.contains("not the probability that the event happened")
	);
	assert_ne!(rob_out.limits.len(), 0);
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

	// Schema matches the committed snapshot in plumb_shared.
	let schema_cmd = bin().args(["cases", "schema", "--json"]).output().unwrap();
	assert!(schema_cmd.status.success());
	let schema_out: CaseSchemaOutput = serde_json::from_slice(&schema_cmd.stdout).unwrap();
	let snapshot: serde_json::Value =
		serde_json::from_str(&std::fs::read_to_string(schema_snapshot_path()).unwrap()).unwrap();
	assert_eq!(schema_out.schema, snapshot);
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
	assert_eq!(skel_out.document.slug, "draft-harbour");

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
