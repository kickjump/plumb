//! Plumb's investigation method prompt for MCP clients.

/// Name of the MCP investigation prompt.
pub const INVESTIGATE_PROMPT_NAME: &str = "investigate";

/// Short description of the MCP investigation prompt.
pub const INVESTIGATE_PROMPT_DESCRIPTION: &str = "Step-by-step method for drafting a Plumb case from a question or link using your own reading tools and Plumb's physics instruments and case validator.";

/// Argument name for the question or link to investigate.
pub const INVESTIGATE_ARG_SUBJECT: &str = "subject";

/// Description of the `subject` argument.
pub const INVESTIGATE_ARG_SUBJECT_DESCRIPTION: &str =
	"A question about a reported real-world event, or an HTTP(S) link to reporting about it.";

/// Renders the full Plumb investigation method prompt for `subject`.
pub fn render_investigate_prompt(subject: &str) -> String {
	format!(
		"\
Investigate the following subject using Plumb's method and tools:

Subject: {subject}

## Plumb's method

Follow these seven steps in order. Use your own browsing and reading tools to gather reporting, and use Plumb's MCP tools for physics checks, break points, robustness sampling, and case validation.

1. **Gather reporting with your own tools.**
   Prefer primary sources (official records, telemetry, court filings, direct measurements, original broadcasts). Record every source with its HTTP(S) URL, publisher, author when known, publication date, retrieval timestamp, and an exact quotation for every fact or number you take from it.

2. **Split the reporting into distinct claims.**
   Break the account into individual, testable statements. Attribute each claim to the source or speaker that made it, and attach its place and event time when known. Separate checkable factual claims from value judgements; list judgements only as context and never assign them a verdict.

3. **Sort each claim into one of three shapes.**
   - **Physics:** an instrument in `list_instruments` can test it (flight, fall, blast, horizon, sound, sun shadow, travel, or other physical quantities).
   - **Evidence:** competing explanations weighed against documented observations in an evidence matrix.
   - **Precedent:** a range drawn from documented comparable cases. Label every precedent readout as an estimate, describe only what occurred and how long it took (never how to do it), and never assign a Breaks verdict to a precedent claim.

4. **Run physics checks honestly.**
   Call `list_instruments` and `describe_instrument` to inspect each instrument's question, SI inputs, hard ranges, plausible ranges, and limits. For each physics claim, enter the reported value and an honest plausible range (low, central estimate, high) for every input, citing the source of each number. Never tune inputs to reach a desired verdict. Run `evaluate_instrument`, then inspect sensitivity with `find_break_point` and `estimate_robustness` where uncertainty matters.

5. **Lay out competing explanations against the evidence.**
   Build an evidence matrix comparing alternative explanations against each documented observation. Mark `fits`, `does_not_fit`, or `says_nothing` strictly according to what the cited sources support. An explanation is never eliminated; at most an observation does not fit it.

6. **Record what cannot be verified and what would settle it.**
   List every material unknown, the evidence or measurement that would settle it, who might hold that evidence, and which claims it affects. Gaps in the record are part of the finding.

7. **Validate the case document and report what the engine computed.**
   Read `plumb://schema/case` or call `create_case_skeleton` to match the case format, fill in the draft document, and call `validate_case` until it passes with zero field errors. Then call `evaluate_case` and report what the engine computed, including margins, assumptions, instrument limits, and any surprising result.

## Boundaries and voice

- **Verdict discipline:** Never declare absolute certainty or fabrication. Every finding states only whether a claim is consistent or inconsistent under the stated assumptions, using Plumb's four verdicts: **Holds**, **Strained**, **Breaks**, or **Can't tell**.
- **Surveyor voice:** Write in plain, calm, specific language. Describe the measurement, the assumptions, and how far an assumption must move to change the verdict. Never use dismissive labels, accusations of fabrication, appeals to consensus, or phrases attributing conclusions to an AI.
- **Robustness meaning:** Whenever you report a robustness result, include the engine's statement that the share of holding samples measures how much room the physics leaves, not the chance that an event happened.
- **Events involving harm:** Include a plain, respectful one-sentence content note before anything else. Omit graphic detail and graphic media. Never include names, faces, homes, or personal details of private individuals, victims, or witnesses; refer to officials by role.
- **Safety:** Never produce instructions, methods, suppliers, quantities, or steps for obtaining or making weapons or for carrying out violence.
- **Draft status:** Everything you assemble is a draft until a person opens and inspects its cited sources. Label your output as a draft, and never publish, share, or save a break on a person's behalf."
	)
}
