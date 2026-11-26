# Writing a case

A case is one JSON document of at most 256 KiB. Start with the
[fictional harbour fixture](../plumb_shared/tests/fixtures/harbour-sound.json)
or the [case schema](../plumb_shared/tests/case.schema.json). Use version 1 for
existing core cases and version 2 for the optional investigation sections or
stable evidence IDs. A reader that supports this format checks the version before
decoding the case fields. Upgrade older clients before serving them version 2.
Clients shipped before this version check can report an unknown JSON field.

Run the same admission checks as the server before submitting a case. The CLI
commands `plumb cases validate` and `plumb cases evaluate` and their MCP
counterparts run explainer admission, as does the standalone validator.

```sh
cargo run -p plumb_shared --features case-renderer --bin validate-case -- cases/starship-flight-15.json
```

Use lowercase ASCII slugs of at most 80 bytes. Source links are absolute HTTP(S)
URLs with no credentials and a 2,048-byte limit. Cite source IDs from the case's
`sources` array. Include a short excerpt when a reader needs to see what a source
actually said. Set `illustrative` for invented examples or numbers.

## Byline and release

`authors` is an optional array of up to 16 declared contributors.

```json
[
  {"kind": "person", "name": "Example Editor"},
  {"kind": "agent", "name": "Example Analyst", "model": "example-model-v1"}
]
```

The case file carries bylines. The server keeps visibility and release receipts on
the stored row. An owned case starts private. Its signed-in owner can release
the revision they reviewed. The server records the account, time and SHA-256 of
the canonical case JSON. Editing the document sends it back to private, even if
a later edit restores the earlier text. The owner can withdraw a release at any
time. Show a case's visibility from the store and label its bylines “Declared
authors.”

The public bundle comes from the files compiled into the running build. Add the file to
`BUNDLED_CASES` in [case.rs](../plumb_shared/src/case.rs) only when it is ready to
ship to server and offline readers. The importer records a `bundled_build`
release and makes omitted bundle rows private on startup.

## Who-benefits ledger

Include one `by_hypothesis` entry for each hypothesis ID. Use
`{"status":"missing","reason":"…"}` to show a missing investigation. A documented
entry has `"status":"documented"` and an `entries` array. Each entry names an
`actor_id`, `kind` (`gain`, `loss` or `action`), `summary` and `source_id`.

The official account is `{"status":"included","hypothesis_id":"…","source_id":"…"}`
or `{"status":"missing","reason":"…"}`. Cite the issuing authority and the
statement giving its explanation. Each actor has an `id`, `name`, `entity` and
`source_id`. Use `state`, `organisation`, `office` with an `institution` and
optional `holder`, or `public_person` with a `public_role` and optional
`affiliation`. Review whether the name refers to a specific entity or a person in
a documented public role. A declared category cannot establish that.

The validator checks that the official account, actor identity and individual
entries cite sources with excerpts. Give each action, gain or loss its own
citation, separate from the actor's identity. Review whether each excerpt
supports the title, classification or statement it accompanies. Show the official
account's citation, entries and reasons for missing evidence with equal prominence
for every hypothesis. Show actor identity and entry excerpts separately. Display
`LEDGER_EPISTEMIC_NOTE` beside the entries and keep them out of the verdict UI.

## Historical precedents

`precedents.items` lists 1–32 illustrative examples. Each needs an `id`, `title`,
`claimed_at_the_time`, `what_turned_out`, `source_ids` and an `outcome` of
`official_account_fell`, `alternative_theory_fell` or `mixed_or_unresolved`.
Include both directional outcomes or supply `missing_direction_reason` for the
one that is absent. Add `time_to_resolution: {"min_days":3,"max_days":5}` only
when the range is known. Present these as selected examples with
`PRECEDENT_SELECTION_NOTE` and the two counts from `PrecedentSet::direction_counts()`.
Show any missing direction and its reason. Editorial review checks the selection
for padding and removes rate claims from the prose.

## Globe walkthrough

`walkthrough` has a `title` and up to 32 stops. Its case needs at least one
hypothesis. Here is one stop using IDs from the harbour fixture.

```json
{
  "id": "harbour-view",
  "camera": {
    "place": {"label": "Map focus: harbour", "point": {"lat_deg": 0, "lon_deg": 0}},
    "height_m": 1800,
    "heading_deg": 0,
    "tilt_deg": 30
  },
  "moment": "2026-01-05T12:00:00Z",
  "caption": "The reported signal delay",
  "narration": [
    {"text": "The observer recorded a delay of 8.7 seconds.", "source_ids": ["field-notes"]}
  ],
  "visible_claim_ids": ["sound-delay"],
  "hypothesis_ids": ["ferry"],
  "duration_ms": 7000
}
```

Use UTC timestamps. The globe clock is the displayed moment, and the camera is
the map focus. Mark estimated positions and paths as illustrative. A path has a
`label`, optional `dashed` and 2–128 `points` with `lat_deg`, `lon_deg` and
`altitude_m`. A mark has a `label`, a `position` in that same shape and optional
`radius_m`. Text fields are literal text for display and speech. Render them
without HTML, Markdown, speech markup, link activation or remote fetches.

Keep captions within 300 bytes and narration sentences within 600 bytes each.
Each sentence cites at least one case claim or source. Each stop is 1–60 seconds.
Across the walkthrough the limits are 10 minutes, 512 path points, 128 marks and
32 KiB of visible text. Review the captions, sentences, timings and plots against
their sources. Declare every explanation presented by a stop.

Any player or exporter must use `CaseDocument::walkthrough_playback()`. Alongside
each declared explanation, show the generated `does_not_fit` rows, their text
and their own citations. Show `NO_CONTRARY_EVIDENCE_NOTE` when the playback
result is `NoneRecorded`. Show the closing balance for
explanations the author did not declare. The balance comes from the current
matrix. Give each row it uses a unique stable `id` next to `text`, `source_ids`
and `fits`. Old rows can omit IDs. The current RPC, CLI and MCP document readers
return case data. Review how the case classifies or omits evidence, and whether
narrated statements agree with the citations.

## Explainers

Each of up to eight `explainers` has an `id`, `title`, one-line `summary`,
`claim_ids`, `source_ids` and a `body`. The body is LeptosKit Agent UI Markdown
with components. A small body could be
`<Stat label="Reported delay" value={8.7} />`. Use the pinned renderer's
`AgentUi::reference()` for supported props and formula signatures. Anchor the
explanation to the case and display its citations with it.

The shared format checks claims, sources and byte budgets (32 KiB per body,
64 KiB combined). Admission refuses typed-input fields, partial parses and
renderer diagnostics. Any explainer player must use a fresh
`case_explainer_renderer()` with evaluation budgets and local document state.
Images, host actions, typed-input components and inline renderer errors are
disabled. Show `EXPLAINER_NOTICE` outside the authored content alongside the
citations. The renderer styles inline links as text. Use cited case sources for
links a reader can open.

Editorial review checks that titles, callouts and statistics cannot be mistaken
for product UI or an engine verdict. It checks any agent-calculated physics,
tests interactions for hidden or one-sided evidence, and compares link labels
with their cited targets. The renderer can enforce the interface rules. A person
has to check what the explainer asks the reader to believe or do.

## Refreshing the schema

```sh
UPDATE_CASE_SCHEMA=1 cargo test -p plumb_shared --test case case_schema_matches_snapshot
```

The schema describes the wire shape. The validator also checks referential
integrity and section limits. Editorial review establishes what the evidence
actually supports.
