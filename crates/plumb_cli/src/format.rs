//! Plain, surveyor-voice text formatting for CLI output and MCP text content blocks.

use std::fmt::Write as _;

use plumb_engine::Finding;
use plumb_engine::InputRole;
use plumb_engine::InputSpec;
use plumb_engine::Inputs;
use plumb_engine::analysis::Crossing;
use plumb_engine::analysis::Direction;
use plumb_engine::unit::pct;
use plumb_engine::unit::sig4;
use plumb_shared::case::ClaimCheck;
use plumb_shared::records::CaseDetail;
use plumb_shared::records::CaseSummary;
use plumb_shared::records::Page;

use crate::ops::Baseline;
use crate::ops::BreakPointOutput;
use crate::ops::BundledCasesOutput;
use crate::ops::CaseSchemaOutput;
use crate::ops::CaseSkeletonOutput;
use crate::ops::ClaimKind;
use crate::ops::DescribeInstrumentOutput;
use crate::ops::EvaluateCaseOutput;
use crate::ops::EvaluateOutput;
use crate::ops::InstrumentListOutput;
use crate::ops::RobustnessOutput;
use crate::ops::ValidateCaseOutput;

/// Formats the instrument catalogue list.
pub fn instrument_list(output: &InstrumentListOutput) -> String {
	let mut out = String::new();
	let id_width = output
		.instruments
		.iter()
		.map(|item| item.id.as_str().len())
		.max()
		.unwrap_or(10)
		.max(10);
	let _ = writeln!(
		out,
		"{:<id_width$}  {:>6}  Question",
		"Instrument", "Inputs"
	);
	let _ = writeln!(out, "{:-<id_width$}  {:->6}  {:-<40}", "", "", "");
	for item in &output.instruments {
		let _ = writeln!(
			out,
			"{:<id_width$}  {:>6}  {}",
			item.id.as_str(),
			item.input_count,
			item.question
		);
	}
	out.trim_end().to_owned()
}

/// Formats one instrument's full specification.
pub fn instrument_detail(output: &DescribeInstrumentOutput) -> String {
	let spec = &output.spec;
	let mut out = String::new();
	let _ = writeln!(out, "{} — {}", spec.id, spec.title);
	if let Some(preset) = &output.vehicle_preset {
		let _ = writeln!(out, "Vehicle preset: {preset}");
	}
	let _ = writeln!(out, "Question: {}", spec.question);
	let _ = writeln!(out, "Claim: {}", spec.claim);

	let _ = writeln!(out, "\nInputs (SI units):");
	for input in &spec.inputs {
		let role = match input.role {
			InputRole::Quantity => "quantity",
			InputRole::Setting => "setting",
		};
		let _ = writeln!(
			out,
			"  {} [{}] ({role}) — {}",
			input.key, input.unit, input.label
		);
		if !input.help.is_empty() {
			let _ = writeln!(out, "    {}", input.help);
		}
		let _ = writeln!(
			out,
			"    hard: {} .. {} | plausible: {} .. {} .. {} (default: {})",
			input.show(input.hard.min),
			input.show(input.hard.max),
			input.show(input.plausible.low),
			input.show(input.plausible.likely),
			input.show(input.plausible.high),
			input.show(input.default_value()),
		);
	}

	if !spec.formulas.is_empty() {
		let _ = writeln!(out, "\nFormulas:");
		for formula in &spec.formulas {
			let _ = writeln!(out, "  {} — {}", formula.expression, formula.meaning);
		}
	}

	write_limits(&mut out, &spec.limits);
	out.trim_end().to_owned()
}

/// Formats a physics engine [`Finding`], always showing assumptions and model limits.
pub fn instrument_finding(output: &EvaluateOutput) -> String {
	let mut out = example_header(output.example);
	write_finding(&mut out, &output.finding);
	out.trim_end().to_owned()
}

fn write_finding(out: &mut String, finding: &Finding) {
	let _ = writeln!(out, "{} -> {}", finding.instrument, finding.verdict.label());
	let _ = writeln!(out, "Claim: {}", finding.claim);
	let _ = writeln!(out, "Summary: {}", finding.summary);

	if !finding.margins.is_empty() {
		let _ = writeln!(out, "\nMargins (tightest first):");
		for margin in &finding.margins {
			let _ = write!(
				out,
				"  - [{}] {}: {} required vs {} available (utilisation {})",
				margin.status.label(),
				margin.label,
				margin.required_text,
				margin.available_text,
				pct(margin.utilisation),
			);
			if let Some(best) = &margin.best_case_text {
				let _ = write!(out, "; best-case model reading {best}");
			}
			out.push('\n');
		}
	}

	if !finding.difficulties.is_empty() {
		let _ = writeln!(out, "\nWhere the difficulty sits:");
		for diff in &finding.difficulties {
			let _ = writeln!(
				out,
				"  - {} ({}): {}",
				diff.title,
				pct(diff.weight),
				diff.explanation
			);
		}
	}

	if !finding.facts.is_empty() {
		let _ = writeln!(out, "\nComputed facts:");
		for fact in &finding.facts {
			let shown = format_fact_value(fact.value, &fact.unit, fact.display.as_ref());
			let _ = writeln!(out, "  - {}: {shown} ({})", fact.label, fact.key);
		}
	}

	write_inputs(out, &finding.inputs, &finding.defaulted);
	write_assumptions(out, &finding.assumptions);
	write_limits(out, &finding.limits);
}

/// Formats a break-point search result alongside baseline assumptions and limits.
pub fn break_point(output: &BreakPointOutput) -> String {
	let bp = &output.break_point;
	let spec = plumb_engine::describe(bp.instrument);
	let input_spec = spec.inputs.iter().find(|item| item.key == bp.key);
	let show =
		|value: f64| -> String { input_spec.map_or_else(|| sig4(value), |item| item.show(value)) };

	let mut out = example_header(output.example);
	let _ = writeln!(out, "{} :: {} ({})", bp.instrument, bp.key, bp.label);
	let _ = writeln!(
		out,
		"Start: {} ({}) | Reported: {} | Plausible: {} .. {} .. {}",
		show(bp.start_value),
		bp.start_verdict.label(),
		show(bp.reported),
		show(bp.plausible.low),
		show(bp.plausible.likely),
		show(bp.plausible.high),
	);
	let _ = writeln!(out, "Summary: {}", bp.summary);

	if let Some(below) = &bp.below {
		write_crossing(&mut out, below, input_spec);
	}
	if let Some(above) = &bp.above {
		write_crossing(&mut out, above, input_spec);
	}

	write_baseline(&mut out, &output.baseline);
	out.trim_end().to_owned()
}

/// Formats a robustness sampling result, always including the non-probability statement and limits.
pub fn robustness(output: &RobustnessOutput) -> String {
	let r = &output.robustness;
	let mut out = example_header(output.example);
	if r.samples == 0 {
		let _ = writeln!(out, "{} robustness", r.instrument);
	} else {
		let _ = writeln!(
			out,
			"{} robustness ({} samples, seed {})",
			r.instrument, r.samples, r.seed
		);
	}
	let _ = writeln!(out, "Summary: {}", r.summary);
	if r.samples > 0 {
		let _ = writeln!(out, "Meaning: {}", r.meaning);
		let _ = writeln!(
			out,
			"Counts: holds={} strained={} breaks={} cant_tell={} invalid={} upstream_failed={}",
			r.counts.holds,
			r.counts.strained,
			r.counts.breaks,
			r.counts.cant_tell,
			r.counts.invalid,
			r.counts.upstream_failed,
		);
	}
	if let Some(share) = r.share_of_samples_holding {
		let _ = writeln!(out, "Share holding (Holds + Strained): {}", pct(share));
	}
	if let Some(comfortable) = r.share_of_samples_holding_comfortably {
		let _ = writeln!(
			out,
			"Share holding comfortably (Holds): {}",
			pct(comfortable)
		);
	}
	if !r.varied.is_empty() {
		let heading = if r.samples == 0 {
			"Single-value ranges (SI)"
		} else {
			"Varied inputs"
		};
		let _ = writeln!(out, "\n{heading}:");
		for item in &r.varied {
			let _ = write!(
				out,
				"  - {} ({}): {} .. {} .. {}",
				item.key, item.label, item.range.low, item.range.likely, item.range.high
			);
			if let Some(p) = item.percentile_when_breaking {
				let _ = write!(out, " [mean break percentile: {}]", pct(p));
			}
			out.push('\n');
		}
	}
	if !r.held_fixed.is_empty() {
		let _ = writeln!(out, "\nHeld fixed: {}", r.held_fixed.join(", "));
	}
	write_baseline(&mut out, &output.baseline);
	if let Some(upstream) = &output.upstream {
		let _ = writeln!(out, "\nUpstream instrument: {}", upstream.instrument);
		write_baseline(&mut out, &upstream.baseline);
	}
	out.trim_end().to_owned()
}

/// Formats case validation output.
pub fn validate_case(output: &ValidateCaseOutput) -> String {
	if output.valid {
		format!(
			"Valid case: {} — {} ({} sources, {} claims)",
			output.slug.as_deref().unwrap_or(""),
			output.title.as_deref().unwrap_or(""),
			output.source_count.unwrap_or(0),
			output.claim_count.unwrap_or(0),
		)
	} else if let Some(error) = &output.error {
		format!("Invalid case at {}: {}", error.field, error.message)
	} else {
		"Invalid case".to_owned()
	}
}

/// Formats case evaluation output as a verdict table plus assumptions and limits per physics claim.
pub fn evaluate_case(output: &EvaluateCaseOutput) -> String {
	let mut out = String::new();
	if output.illustrative {
		let _ = writeln!(out, "Note: illustrative sample values.");
	}
	let _ = writeln!(out, "{} — {}", output.slug, output.title);
	let _ = writeln!(out, "{}\n", output.summary);

	let id_width = output
		.claims
		.iter()
		.map(|claim| claim.id.len())
		.max()
		.unwrap_or(5)
		.max(5);
	let inst_width = output
		.claims
		.iter()
		.map(|claim| claim.instrument.map_or(1, |id| id.as_str().len()))
		.max()
		.unwrap_or(10)
		.max(10);

	let _ = writeln!(
		out,
		"{:<id_width$}  {:<8}  {:<inst_width$}  {:<10}  Summary",
		"Claim", "Kind", "Instrument", "Verdict"
	);
	let _ = writeln!(
		out,
		"{:-<id_width$}  {:-<8}  {:-<inst_width$}  {:-<10}  {:-<36}",
		"", "", "", "", ""
	);

	for claim in &output.claims {
		let kind = match claim.kind {
			ClaimKind::Physics => "physics",
			ClaimKind::Evidence => "evidence",
		};
		let instrument = claim.instrument.map_or("-", |id| id.as_str());
		let _ = writeln!(
			out,
			"{:<id_width$}  {:<8}  {:<inst_width$}  {:<10}  {}",
			claim.id,
			kind,
			instrument,
			claim.verdict.label(),
			claim.summary
		);
	}

	let _ = writeln!(
		out,
		"\nVerdicts: holds={} strained={} breaks={} cant_tell={}",
		output.counts.holds, output.counts.strained, output.counts.breaks, output.counts.cant_tell,
	);

	for claim in &output.claims {
		if let Some(finding) = &claim.finding {
			let _ = writeln!(
				out,
				"\n[{}] {} ({})",
				claim.id,
				finding.instrument,
				finding.verdict.label()
			);
			write_inputs(&mut out, &finding.inputs, &finding.defaulted);
			write_assumptions(&mut out, &finding.assumptions);
			write_limits(&mut out, &finding.limits);
		}
	}

	out.trim_end().to_owned()
}

/// Formats the bundled cases list.
pub fn bundled_cases(output: &BundledCasesOutput) -> String {
	if output.cases.is_empty() {
		return "No bundled cases are shipped with this build.".to_owned();
	}
	let mut out = String::new();
	let slug_width = output
		.cases
		.iter()
		.map(|item| item.slug.len())
		.max()
		.unwrap_or(4)
		.max(4);
	let _ = writeln!(out, "{:<slug_width$}  {:>6}  Title", "Slug", "Claims");
	let _ = writeln!(out, "{:-<slug_width$}  {:->6}  {:-<32}", "", "", "");
	for item in &output.cases {
		let _ = writeln!(
			out,
			"{:<slug_width$}  {:>6}  {}",
			item.slug, item.claim_count, item.title
		);
	}
	out.trim_end().to_owned()
}

/// Formats the case JSON Schema output as pretty JSON.
pub fn case_schema(output: &CaseSchemaOutput) -> String {
	serde_json::to_string_pretty(&output.schema).unwrap_or_else(|_| output.schema.to_string())
}

/// Formats a newly created skeleton case document as pretty JSON.
pub fn case_skeleton(output: &CaseSkeletonOutput) -> String {
	let json = serde_json::to_string_pretty(&output.document).unwrap_or_else(|_| "{}".to_owned());
	format!("{}\n\n{json}", output.note)
}

/// Formats a page of public cases returned by a Plumb server.
pub fn server_case_list(page: &Page<CaseSummary>) -> String {
	if page.items.is_empty() {
		return "No public cases returned by the server.".to_owned();
	}
	let mut out = String::new();
	let slug_width = page
		.items
		.iter()
		.map(|item| item.slug.len())
		.max()
		.unwrap_or(4)
		.max(4);
	let _ = writeln!(out, "{:<slug_width$}  Verdicts (H/S/B/?)  Title", "Slug");
	let _ = writeln!(out, "{:-<slug_width$}  {:-<18}  {:-<32}", "", "", "");
	for item in &page.items {
		let counts = format!(
			"{}/{}/{}/{}",
			item.verdicts.holds,
			item.verdicts.strained,
			item.verdicts.breaks,
			item.verdicts.cant_tell,
		);
		let illustrative = if item.illustrative {
			" (illustrative)"
		} else {
			""
		};
		let _ = writeln!(
			out,
			"{:<slug_width$}  {:<18}  {}{illustrative}",
			item.slug, counts, item.title
		);
	}
	if let Some(next) = page.next_offset {
		let _ = writeln!(out, "\nNext offset: {next}");
	}
	out.trim_end().to_owned()
}

/// Formats one case fetched from a Plumb server.
pub fn server_case_detail(detail: &CaseDetail) -> String {
	let mut out = String::new();
	if detail.document.illustrative {
		let _ = writeln!(out, "Note: illustrative sample values.");
	}
	let _ = writeln!(out, "{} — {}", detail.document.slug, detail.document.title);
	let _ = writeln!(
		out,
		"Visibility: {}",
		if detail.public { "public" } else { "private" }
	);
	let _ = writeln!(out, "{}\n", detail.document.summary);
	for claim in &detail.document.claims {
		if let Some(finding) = detail.findings.get(&claim.id) {
			let _ = writeln!(
				out,
				"- [{}] {} ({}) — {}",
				claim.id,
				finding.verdict.label(),
				finding.instrument,
				finding.summary
			);
			write_inputs(&mut out, &finding.inputs, &finding.defaulted);
			write_assumptions(&mut out, &finding.assumptions);
			write_limits(&mut out, &finding.limits);
		} else {
			let reason = match claim.check {
				ClaimCheck::Physics(_) => "physics result unavailable",
				ClaimCheck::Evidence(_) => "evidence",
			};
			let _ = writeln!(
				out,
				"- [{}] Can't tell ({reason}) — {}",
				claim.id, claim.statement
			);
		}
	}
	out.trim_end().to_owned()
}

fn example_header(example: bool) -> String {
	if example {
		"Instrument example only. It does not assess a reported claim.\n".to_owned()
	} else {
		String::new()
	}
}

fn write_baseline(out: &mut String, baseline: &Baseline) {
	write_inputs(out, &baseline.inputs, &baseline.defaulted);
	if let Some(error) = &baseline.baseline_error {
		let _ = writeln!(out, "\nStarting combination unavailable: {error}");
	}
	write_assumptions(out, &baseline.assumptions);
	write_limits(out, &baseline.limits);
}

fn write_inputs(out: &mut String, inputs: &Inputs, defaulted: &[String]) {
	let _ = writeln!(out, "\nInputs used (SI):");
	for (key, value) in &inputs.0 {
		let origin = if defaulted.contains(key) {
			" (example value)"
		} else {
			""
		};
		let _ = writeln!(out, "  - {key} = {value}{origin}");
	}
}

fn write_crossing(out: &mut String, crossing: &Crossing, spec: Option<&InputSpec>) {
	let dir = match crossing.direction {
		Direction::Below => "Below",
		Direction::Above => "Above",
	};
	let show = |value: f64| -> String { spec.map_or_else(|| sig4(value), |item| item.show(value)) };
	let zone = if crossing.outside_plausible {
		"outside plausible range"
	} else {
		"inside plausible range"
	};
	let _ = writeln!(
		out,
		"  {dir}: {} -> {} ({zone}; plausible edge {})",
		show(crossing.value),
		crossing.verdict_there.label(),
		show(crossing.plausible_edge),
	);
}

fn write_assumptions(out: &mut String, assumptions: &[plumb_engine::Assumption]) {
	if assumptions.is_empty() {
		return;
	}
	let _ = writeln!(out, "\nAssumptions:");
	for assumption in assumptions {
		match &assumption.key {
			Some(key) => {
				let _ = writeln!(out, "  - [{key}] {}", assumption.text);
			}
			None => {
				let _ = writeln!(out, "  - {}", assumption.text);
			}
		}
	}
}

fn write_limits(out: &mut String, limits: &[String]) {
	if limits.is_empty() {
		return;
	}
	let _ = writeln!(out, "\nModel limits:");
	for limit in limits {
		let _ = writeln!(out, "  - {limit}");
	}
}

fn format_fact_value(
	value: f64,
	unit: &str,
	display: Option<&plumb_engine::unit::DisplayUnit>,
) -> String {
	let (shown, sym) = display.map_or((value, unit), |item| {
		(value * item.scale + item.offset, item.symbol.as_str())
	});
	if sym == "1" {
		sig4(shown)
	} else {
		format!("{} {sym}", sig4(shown))
	}
}
