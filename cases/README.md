# Bundled cases

Add a case as `<slug>.json` and register it with `include_str!` in
`plumb_shared::case::BUNDLED_CASES`. The same list is available to offline
clients and seeds public cases at server startup. See
[the case schema](../plumb_shared/tests/case.schema.json) and the illustrative
test fixture [harbour-sound.json](../plumb_shared/tests/fixtures/harbour-sound.json).

## Document versions

- **`"version": 1`** — Core case format (`slug`, `title`, `summary`, `prompt`, `illustrative`, `place`, `time`, `sources`, `claims`, `hypotheses`, `evidence`, `unknowns`). Existing version 1 documents continue to load unchanged.
- **`"version": 2`** — Required whenever any extended investigation section below is present (`authorship`, `ledger`, `precedents`, `corpus`, `walkthrough`, `explainers`). All six sections are optional. Because `CaseDocument` uses `deny_unknown_fields`, bumping to version 2 makes compatibility explicit for older readers.

The whole JSON file is capped at **256 KiB**. Every identifier (`id`, `slug`) uses lowercase ASCII letters and digits separated by single hyphens (`^[a-z0-9]+(-[a-z0-9]+)*$`, max 80 bytes). Every URL must be an ordinary `http://` or `https://` address without credentials (max 2048 bytes).

---

## 1. Authorship and draft status (`authorship`)

Records who made the case, whether a person has reviewed it, and whether it is a draft or published.

- `authors` (1–16): each entry is either:
  - `{"kind": "person", "name": "..."}`
  - `{"kind": "agent", "name": "...", "model": "..."}` — `model` is required.
- `review` (optional): `{"reviewer": "...", "reviewed_at": "<RFC3339 UTC>", "note": "..."}`.
- `publication`: either:
  - `{"status": "draft"}`
  - `{"status": "published", "published_by": "...", "published_at": "<RFC3339 UTC>"}`

**Rules enforced by validation and publishing:**
- Anything drafted with an `agent` author **cannot** have `status: "published"` unless `review` is present and `published_at >= review.reviewed_at`.
- Neither `review.reviewer` nor `publication.published_by` may match an authoring agent's `name` or `model`.
- `plumb_backend::publish_cases` refuses any document whose `publication.status` is `"draft"`.

```json
"authorship": {
  "authors": [
    {"kind": "agent", "name": "Plumb Analyst", "model": "gemini-4-neon"}
  ],
  "review": null,
  "publication": {"status": "draft"}
}
```

---

## 2. Who-benefits ledger (`ledger`)

Records what specific actors gained, lost, and did under **every** explanation in `hypotheses`.

- `epistemic_note` (required): must match verbatim:
  `"Motive is not proof. Gains, losses, and actions under an explanation never establish or imply a verdict."`
- `official_account` (required):
  - `{"status": "included", "hypothesis_id": "<id in hypotheses>"}` — when the official account is among `hypotheses`, or
  - `{"status": "missing", "reason": "..."}` — when no official account is included.
- `actors` (0–64): specific, sourced entities only (`id`, `name`, `entity`, `source_ids` with >= 1 source). Allowed `entity` kinds:
  - `{"kind": "state"}`
  - `{"kind": "organisation"}`
  - `{"kind": "office", "institution": "...", "holder": "..."}` (`holder` optional)
  - `{"kind": "public_person", "public_role": "...", "affiliation": "..."}` (`public_role` required; `affiliation` optional)
  - Demographic categories (ethnic groups, religions, nationalities as peoples) do not exist in the schema, and unnamed collectives such as `"they"` or `"elites"` are rejected.
- `by_hypothesis` (required map): **must have one key for every hypothesis in `hypotheses`** (no missing or extra keys). Each value is either:
  - `{"status": "documented", "entries": [...]}` (1–32 entries), where each entry has `actor_id`, `kind` (`"gain"`, `"loss"`, or `"action"`), `summary`, and `source_ids` (>= 1 source). No verdict, score, or weighting fields exist.
  - `{"status": "missing", "reason": "..."}` — explicit explanation of why that hypothesis's ledger is absent.

---

## 3. Historical precedents (`precedents`)

Records comparable historical events in **both** directions, plus how the set was chosen.

- `selection` (required):
  - `{"kind": "illustrative", "criterion": "..."}` — hand-picked examples. Has no rate field and rejects percentage or fraction rate claims (`80%`, `75 percent`, `4 out of 5`) in `criterion`.
  - `{"kind": "exhaustive", "inclusion_rule": "...", "rate_note": "..."}` — reproducible inclusion rule over a stated population and window; optional `rate_note` is allowed only here.
- `items` (1–32): each precedent has:
  - `id`, `title`
  - `claimed_at_the_time`, `what_turned_out`
  - `time_to_resolution`: `{"min_days": <u32>, "max_days": <u32>, "note": "..."}` (`min_days <= max_days <= 365000`)
  - `outcome`: `"official_account_fell"`, `"alternative_theory_fell"`, or `"mixed_or_unresolved"`
  - `source_ids`: >= 1 source ID from `sources`.

---

## 4. Context corpus (`corpus`)

Stores the bounded questions put to Plumb's atlas store (`plumb_atlas`) and specific records pinned by ID and link — **never copies of articles**.

- `publication_note`: **required** whenever `corpus` includes any `news` query or `pinned_publications`, and must match verbatim:
  `"Publication evidence only: a news item is evidence that something was published, not that it happened."`
- `queries` (1–24), each with a unique slug `id` and inclusive `time: {"start": "...", "end": "..."}` (`start <= end`):
  - `{"kind": "events", "id": "...", "time": {...}, "area": {"place": {...}, "radius_km": 50.0}, "event_kinds": [...], "source_slug": "...", "note": "..."}` (`area`, `event_kinds`, `source_slug`, `note` optional; `radius_km` in `0.001..=20050.0`; `event_kinds` from `earthquake`, `storm`, `wildfire`, `volcanic_activity`, `launch`, `armed_conflict`, `protest`, `political_event`, `disaster`, `other`).
  - `{"kind": "news", "id": "...", "subject": "...", "time": {...}, "area": {...}, "note": "..."}` (`subject` 1–120 chars, no control characters).
- `pinned_events` (0–64): catalogue records of occurrences (`source_slug`, `source_event_id`, optional web `url`, optional `query_id` referencing an `events` query, `note`).
- `pinned_publications` (0–64): publication records kept strictly separate from events (`source_slug`, `atlas_item_id`, required web `url`, `publisher`, `headline` <= 300 bytes, optional `published_at`, optional `query_id` referencing a `news` query, `note` <= 400 bytes). Unknown fields such as full article bodies are rejected.

---

## 5. Narrated walkthrough (`walkthrough`)

Pure data played by Plumb's globe — never code, HTML, or remote media.

- `title` (<= 160 bytes) and `steps` (1–32, unique slug `id`s; total duration <= 600,000 ms; total path points <= 512; total marks <= 128; combined text <= 32 KiB).
- Each step has:
  - `camera`: `{"place": {"label": "...", "point": {"lat_deg": ..., "lon_deg": ...}}, "height_m": 20..=100000000, "heading_deg": 0..=360, "tilt_deg": 0..=89.9}`
  - `moment`: RFC 3339 UTC timestamp displayed on the globe
  - `visible_claim_ids`: claim IDs shown on screen
  - `paths` (0–8 per step): `{"label": "...", "points": [{"lat_deg": ..., "lon_deg": ..., "altitude_m": -500..=100000000}, ...], "dashed": false}` (2–128 points per path)
  - `marks` (0–16 per step): `{"label": "...", "position": {...}, "radius_m": 1..=20000000}` (`radius_m` optional)
  - `caption` (<= 300 bytes)
  - `narration`: `{"text": "...", "claim_ids": [...], "source_ids": [...]}` — `text` <= 600 bytes, and **at least one of `claim_ids` or `source_ids` must be non-empty**
  - `duration_ms`: `1000..=60000`
  - `hypothesis_ids`: hypotheses presented in this step
  - `evidence_indices`: 0-based indices into `CaseDocument.evidence` covered by this step
- **Anti-one-sidedness (Rule 7):**
  - Every `evidence_indices` entry on a step must be backed by citing at least one of that evidence row's `source_ids` in `step.narration.source_ids`.
  - If any step presents a hypothesis in `hypothesis_ids`, the walkthrough's steps **must** cover every row of `CaseDocument.evidence` marked `"does_not_fit"` for that hypothesis, or validation rejects the walkthrough.
- **Safety (Rule 6):** no control characters, HTML/XML tags, Markdown images (`![...](...)`), or disallowed URI schemes (`javascript:`, `vbscript:`, `data:`, `blob:`, `file:`). Any embedded `scheme://...` link must be an ordinary HTTP(S) web URL.

---

## 6. Agent-written explainers (`explainers`)

Zero to eight interactive explainers stored as `leptoskit_agent_ui` Markdown-with-components markup (`<= 32 KiB` each, `<= 64 KiB` combined).

Each explainer has:
- `id` (unique slug), `title` (<= 160 bytes), `summary` (single line, <= 320 bytes)
- `claim_ids` (>= 1 claim ID in the case)
- `source_ids` (>= 1 source ID in the case)
- `body`: `leptoskit_agent_ui` document validated statically against:
  - **Built-in components only** (24 components): `View`, `Text`, `Stack`, `Row`, `Card`, `Callout`, `Divider`, `Show`, `Var`, `Let`, `Stat`, `Progress`, `Spinner`, `Chart`, `Series`, `DataTable`, `Button`, `Pressable`, `Slider`, `Stepper`, `NumberField`, `TextField`, `Choice`, `Toggle`. Raw HTML tags (`<div>`, `<script>`, `<!--`, etc.) and unknown components are refused.
  - **Component rules:** `<Series>` only directly inside `<Chart>` (<= 8 series, <= 500 points); `<Pressable>` holds inert components only (no buttons or inputs inside); leaf components take no children; no `{...spread}` attributes; all required props present.
  - **Class rules:** max 512 bytes and 32 classes per element; positioning/overlay/scrolling classes refused (`absolute`, `fixed`, `sticky`, `inset`, `top-`, `right-`, `bottom-`, `left-`, `start-`, `end-`, `z-`, `translate`, negative utilities `-*`, `*-screen`, `overflow-visible`, `overflow-scroll`, `overflow-auto`, `overflow-x-`, `overflow-y-`), including inside `class={...}` string literals.
  - **Formulas and state:** max 128 variables (`<Var>` / `<Let>`), formulas <= 2048 bytes and depth <= 32 using only the 27 built-in `leptoskit_agent_ui` functions (`sum`, `avg`, `min`, `max`, `len`, `round`, `floor`, `ceil`, `abs`, `clamp`, `pow`, `if`, `money`, `percent`, `format`, `text`, `number`, `range`, `repeat`, `cumsum`, `growth`, `get`, `pluck`, `contains`, `join`, `reverse`, `slice`), all referenced variables declared, no `<Let>` cycles, and `bind`/`set` targeting a `<Var>`.
  - **No remote resources / safe links:** Markdown images `![...](...)` and disallowed URI schemes are refused; every Markdown link `[label](url)` must be an ordinary `http://` or `https://` URL.

## Refreshing the schema snapshot

After changing any type in `plumb_shared/src/case`, refresh `plumb_shared/tests/case.schema.json`:

```bash
UPDATE_CASE_SCHEMA=1 cargo test -p plumb_shared --test case case_schema_matches_snapshot
```
