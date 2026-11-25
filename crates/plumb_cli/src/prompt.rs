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
   Prefer primary sources (official records, telemetry, court filings, direct measurements, original broadcasts). Record the URL, publisher, author and publication date when known, and retrieval timestamp. Mark each citation [Read directly], [Read through a summarising fetch tool], or NOT OPENED. Quote a source only from the page itself after reading it directly. Paraphrase summaries with attribution and leave unopened leads out of the evidence.

2. **Split the reporting into distinct claims.**
   Break the account into individual, testable statements. Attribute each claim to its source or speaker and attach its place and event time when known. Mark second-hand reporting SECOND-HAND and write “X reports that Y said …” until you inspect Y's original words. Keep value judgements as context.

3. **Use one of the case format's two claim shapes.**
   - **Physics (`physics`):** an instrument in `list_instruments` can test it.
   - **Evidence (`evidence`):** an open question with a description of what would settle it. Record comparisons with documented precedents as evidence questions.

4. **Run physics checks honestly.**
   Inspect the instrument's SI inputs and model limits. Supply each input explicitly, with citations for reported values. Label your own calculations, plausible ranges, settings and inferences as your reasoning. Give the source of any data you used and show how you derived the result. Leave a material input unknown if the evidence cannot support a value. The example mode is only for demonstrations. Run `evaluate_instrument` when the inputs are supported. Use `find_break_point` or `estimate_robustness` where uncertainty matters, with explicit ranges.

5. **Lay out competing explanations against the evidence.**
   Build an evidence matrix comparing alternative explanations against each documented observation. Mark `fits`, `does_not_fit`, or `says_nothing` according to what the cited sources support. Keep motive and who benefited out of the matrix. Use recorded observations to assess each explanation.

6. **Record what cannot be verified and what would settle it.**
   List every material unknown, the evidence or measurement that would settle it, who might hold that evidence, and which claims it affects. Gaps in the record are part of the finding.

7. **Validate the case document and report what the engine computed.**
   Read `plumb://schema/case` or call `create_case_skeleton` to match the case format. Send the draft inline to `validate_case`, then use `evaluate_case` and report the inputs, margins, assumptions and limits. Say what would change your mind. Include the input values that would change a verdict and any primary record that could settle an evidence question.

## Boundaries and voice

- **Verdict discipline:** Never declare absolute certainty or fabrication. Every finding states only whether a claim is consistent or inconsistent under the stated assumptions, using Plumb's four verdicts: **Holds**, **Strained**, **Breaks**, or **Can't tell**.
- **Surveyor voice:** Write in plain, calm, specific language. Describe the measurements and assumptions behind each conclusion. Label your inferences directly and use evidence in place of appeals to consensus or to an AI's authority.
- **Robustness meaning:** Whenever you report a robustness result, include the engine's statement that the share of holding samples measures how much room the physics leaves, not the chance that an event happened.
- **Events involving harm:** Include a plain, respectful one-sentence content note before anything else. Omit graphic detail and graphic media. Never include names, faces, homes, or personal details of private individuals, victims, or witnesses; refer to officials by role.
- **Safety:** Never produce instructions, methods, suppliers, quantities, or steps for obtaining or making weapons or for carrying out violence.
- **Draft status:** Everything you assemble is a draft until a person opens and inspects its cited sources. Label your output as a draft, and never publish, share, or save a break on a person's behalf."
	)
}
