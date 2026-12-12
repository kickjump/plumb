# Plumb

**Is the story plumb?** Plumb is a reality checker on a 3D globe. Take something reported about the real world, such as a rocket launch, an explosion, or a journey, and test each claim in it against physics: what it would take, where the difficulty lies, and how much room the uncertainty leaves.

Every finding reads "consistent or inconsistent under these assumptions", never "the truth".

## Status

Browse cases on the globe, open a claim, and move its dials to see the engine’s verdict and geometry change. Web renders the globe with WebGPU. Native apps use the same investigation screens over a dark backdrop.

## Layout

| Path                                          | What it holds                                         |
| --------------------------------------------- | ----------------------------------------------------- |
| `plumb_app/`                                  | Shared UI, routes, account screens and extension code |
| `src/`, `plumb_backend/`, `plumb_shared/`       | SSR server, backend and shared types                  |
| `plumb_db/`, `migrations/`                     | SQLite schema and committed migrations                |
| `android/`, `ios/`, `linux/`, `macos/`, `windows/` | Native host projects                            |
| `web/`, `assets/`                             | Web entry point and styles                            |
| `crates/`, `xtask/`                            | Project libraries and Cargo tasks                     |
| `leptoskit.toml`, `monosecret.toml`              | Build configuration and secret declarations          |

## Develop

Run these from the workspace root. On this Mac, use the mr boxington Cargo shim on `PATH`. Release web builds need Binaryen (`wasm-opt`) and esbuild on `PATH`.

```bash
cargo xtask lk -- --version
cargo xtask lk -- doctor --all
cargo fmt --all --check
cargo xtask lk -- lint --deny-warnings
cargo xtask lk -- db check
cargo xtask lk -- build --platform web --release
cargo xtask lk -- build --platform extension
```

Linux CI installs GTK 4 and ALSA development libraries. Run these after the LeptosKit lint, which prepares the Linux host's registrant. The excluded native crates need their own platform toolchains.

```bash
cargo clippy --locked --workspace --all-targets --exclude plumb_android --exclude plumb_ios --exclude plumb_macos --exclude plumb_windows -- -D warnings
cargo test --locked --workspace --exclude plumb_android --exclude plumb_ios --exclude plumb_macos --exclude plumb_windows
cargo check --locked --target wasm32-unknown-unknown -p plumb_engine -p plumb_globe --features plumb_globe/web
```

### Globe imagery

Run `cargo xtask assets` from the workspace root before building or starting the web app with imagery. It generates the instant and standard texture sets and a bright-star catalogue in the ignored `assets/generated/globe/` directory. LeptosKit copies the shared assets to the web output and serves them under `/assets/generated/globe/`. Restart the web build or dev process after generating them. Builds and tests also work without these files. The investigation screens stay usable over a dark backdrop when the browser cannot load the initial textures or use WebGPU.

### Data and RPC

A case is a versioned JSON document with its sources, claims, evidence matrix and
unknowns. SQLite indexes its slug, ownership, visibility, title, location and
event time. A write validates the document and refreshes the row metadata.
Physics claims store their instrument, SI inputs and cited ranges. The server
runs the current engine on each read. Evidence questions count as Can't tell.

See [the case schema](plumb_shared/tests/case.schema.json) and the
[test fixture](plumb_shared/tests/fixtures/harbour-sound.json) for the format.
Register bundled files in [the bundled case list](plumb_shared/src/case.rs).
After migrations, server startup imports the cases compiled into the build in one
transaction. Changed files update the existing row by slug and preserve its ID.
Identical files leave the row untouched. Omitted bundle rows become private. An
owned slug stops the import. Owned cases start private, and each edited revision
needs a signed-in owner release. The owner can withdraw a release. Case lists
omit documents that need a newer reader. `list_public_cases_with_count` returns
their `skipped_newer` count for the requested page.
The same bundle is embedded for offline clients. See the
[case authoring guide](cases/README.md) for the admission checks and playback
contract. Refresh the schema snapshot
with `UPDATE_CASE_SCHEMA=1 cargo test -p plumb_shared --test case case_schema_matches_snapshot`.

Rolling back a deployment that has stored version 2 cases requires a verified
pre-upgrade database backup. Restore it before starting the older build. The
down migration refuses to strip authored case sections or stable evidence IDs.

Server operations use LeptosKit JSON RPC at `POST /rpc/<operation>`.
The generated Rust request types live under `plumb_backend::rpc`. Client
builds can use that crate without its `server` feature. Other languages can
use the LeptosKit RPC spec. Lists default to 20 rows, allow up to 50 and
return a continuation offset when another page is available.

| Records | Operations | Access |
| ------- | ---------- | ------ |
| Cases | `list_public_cases`, `get_case`, `list_my_cases` | Public or owned by the caller |
| Walkthrough audio | `walkthrough_audio` | Released public cases and the caller's own cases |
| Clips | `list_clips`, `get_clip`, `save_clip`, `update_clip`, `delete_clip` | Owner only |
| Saved breaks | `save_break`, `count_breaks`, `list_breaks` | Visible to case readers. Saving requires sign-in and the server verifies that the submitted inputs break or rescue the claim |
| Questions and answers | `nearby_questions`, `get_question`, `ask_question`, `answer_question` | Public reads and signed-in writes. Answers show the author's display name only with permission |

Cases link to `/case?slug=…` and claims link to `/claim?slug=…&claim=…`. The web app runs dial evaluations and break-point searches in the same worker. Each search holds the other dials fixed. Native and extension guests offer manual adjustments and the documented Limit edge. Full searches are available in the web app.

The interface uses LeptosKit Skribble for paper surfaces, controls, and the chart specimen in `/kit`. Plumb composes the same ink primitives for its bob, stamps, ruler, and globe labels. The ruler marks settings the engine has evaluated with the other dials fixed. The web worker reports samples in batches, and unmarked settings remain unknown. The reported finding stays visible while a push is tried. Choose light or dark paper on the home screen.

Choose **Open walkthrough** on a case that has one. It opens paused. Stops show their citations. Plumb inserts contrary evidence from the case’s current matrix after any stop that presents an explanation. A forward jump pauses at the first unread insert. Links such as `/walkthrough?slug=starship-flight-15&stop=booster-loss` open directly at a paused stop. Playback uses captions today. Native apps show the same stops and controls over the placeholder.

Nearby searches accept radii from 1 metre to 200 km. SQLite uses an R*Tree to
narrow the search, then measures and sorts by WGS 84 geodesic distance. The
stored coordinates describe the subject of the question. The search point is
used only for the query. A question can surface a case link while that case
is public.

The server keeps LeptosKit's default per-minute rate limits of 120 anonymous
or 600 signed-in calls per caller. Tighter limits on `ask_question` and
`answer_question` would help curb public spam. A lower cap on case-list calls
would limit expensive batches of physics evaluations if needed.

### Walkthrough narration

Set `ELEVENLABS_API_KEY` in the server's Monosecret provider and restart
the server to enable narration. Use a paid ElevenLabs plan with Voice
Library API access. Set `PLUMB_NARRATION_VOICE` to `elara` (default),
`eldrin`, or `talia`. These are ElevenLabs Infinity stock voices. With no
key, walkthroughs continue to show captions and previously stored audio
stays available. [ElevenLabs Voice Library](https://elevenlabs.io/docs/eleven-creative/voices/voice-library).

The signed-in owner calls `POST /walkthrough/narrate` with
`{"slug":"…","dry_run":true}`. Show `disclosure`, `characters_to_send`,
`characters_already_stored`, and any `deferred` stops to the owner. On
approval, post the same slug with `dry_run: false` and the returned
`confirmation`. Each confirmation is single-use and expires after 15
minutes. A case edit, change in synthesis settings or quoted work, or a
newer preview for that case requires a fresh confirmation.

Plumb sends the authored narration sentences plus any generated explanation
titles and contrary-evidence text, including from private drafts, to
`api.elevenlabs.io`. The request includes the stock voice, model, and
synthesis settings. The API has request logging on by default and makes
zero retention available to Enterprise customers. The terms describe how
ElevenLabs uses content to improve the service and the training opt-out
under **Terms and Privacy → Data use**. Operators bundling the service for
end users should check the applicable agreement and OEM requirements.
The OEM terms describe Scale, Business, Enterprise or equivalent plans,
consent for storage and processing, and end-user agreements.
[Create speech](https://elevenlabs.io/docs/api-reference/text-to-speech/convert/) ·
[Terms](https://elevenlabs.io/terms-of-use) · [EEA, Swiss and UK terms](https://elevenlabs.io/terms-of-use-eu) ·
[OEM terms](https://elevenlabs.io/oem-terms).

The limits are 10,000 characters per walkthrough, 20,000 per account per
UTC day, and 100,000 per server database per UTC day. Each account can
run one job at a time. A provider request has 15 seconds and a 2 MiB
response cap, and the whole job has nine minutes. Attempts count toward
both daily budgets as soon as they start. Concurrent jobs can use up the
server quota between stops. Earlier completed clips remain playable.
When the provider might have charged for a failed request, the paying
account can preview the remaining stops and retry the failed one after an
hour. The `deferred` entries give zero-based playback indices and UTC Unix
retry timestamps. A different account generates and pays for its own clips.

The store allows 1 GiB of MP3 data, including space reserved for in-flight
responses. A full store returns `narration_storage_full` before the next
provider call. Hourly maintenance removes audio after seven days without
a current case reference. Back up SQLite before rolling back narration.
The migration refuses rollback while it holds audio or today's usage.

An operator can inspect uncertain attempts with the local SQLite CLI.

```sh
sqlite3 "$db_path" <<'SQL'
SELECT account, hash, characters, datetime(retry_at, 'unixepoch') AS retry_utc
  FROM walkthrough_audio WHERE audio IS NULL AND retry_at > unixepoch()
  AND coalesce(expires_at, 0) <= unixepoch();
SQL
```

After checking provider billing, clear the wait for a specific inactive
attempt using the account and request hash from that query. This preserves
the daily usage already charged.

```sh
sqlite3 "$db_path" <<'SQL'
.parameter init
.parameter set @account 'PASTE_ACCOUNT_UUID'
.parameter set @hash 'PASTE_REQUEST_HASH'
UPDATE walkthrough_audio SET retry_at = unixepoch()
WHERE account = @account AND hash = @hash AND audio IS NULL
  AND retry_at > unixepoch() AND coalesce(expires_at, 0) <= unixepoch();
SQL
```

Players call `POST /rpc/walkthrough_audio` with `{"slug":"…"}`. Check the
returned `revision` against the current document. `clips` has one entry per
step the player shows — the author's stop, the inserted contrary evidence,
and the closing balance — in playback order. Each entry carries the
`step_index` it belongs to and its `kind` (`authored`, `insert`, or
`closing`). A null `hash` plays with captions alone. The shared
`PlaybackStep::spoken_units()` gives the text for each spoken step. Treat
each returned hash as an opaque audio address and fetch it from
`GET /walkthrough-audio/{slug}/{hash}.mp3` using the same session as the
case. Plumb checks case visibility and current playback text on each
fetch. Draft audio is uncached. Browsers can keep released audio for a
year, including copies downloaded before a release was withdrawn.

### CLI and MCP server

`crates/plumb_cli` builds the `plumb` binary, exposing one shared set of
operations from the terminal and over MCP (Model Context Protocol, stdio).
The root package builds the web server as `plumb-server`. The workspace
test suite checks that each binary has a unique name.
Pass `--json` to print the matching MCP tool's structured output. Commands
exit 0 on success, including physics verdicts of Breaks, and 1 on failure.
With `--json`, command failures print an `error` object with a message and
a field when available. An invalid case also has `valid: false`. Usage errors
are reported on stderr and exit 2.

Build the binary:

```bash
cargo build --release -p plumb_cli
```

Commands:

```bash
# Discover instruments and inspect their SI inputs, ranges, and limits
plumb instruments list
plumb instruments describe sound.arrival

# Demonstrate the instruments using their example inputs
plumb check evaluate sound.arrival --example
plumb check break-point sound.arrival --example --key delay
plumb check robustness sound.arrival --example --samples 100 --seed 1

# Work with case documents (pass `-` to read from stdin)
plumb cases validate plumb_shared/tests/fixtures/harbour-sound.json
plumb cases evaluate plumb_shared/tests/fixtures/harbour-sound.json
plumb cases bundled
plumb cases schema
plumb cases new --slug draft-case --title "Draft case" --instrument sound.arrival -o draft.json

# Optional: query a Plumb server (offline unless `--server` or `PLUMB_SERVER_URL` is set)
PLUMB_SERVER_URL=https://plumb.example plumb server list-cases
PLUMB_SERVER_URL=https://plumb.example plumb server get-case harbour-sound

# Run the MCP server over stdio (completely offline unless a server URL is configured)
plumb mcp
```

For a reported claim, supply every SI input listed by `instruments describe`.
Give break-point searches an explicit `--plausible LOW,CENTRAL,HIGH` range and
use `--range KEY=LOW,CENTRAL,HIGH` for each input sampled in robustness. The
range's central value supplies a baseline when no fixed value is given. A vehicle
preset shows values you can copy into a check. Case commands read regular files
or stdin up to 256 KiB. Pick a new path for `cases new --output`.

To query a server, configure `--server` or `PLUMB_SERVER_URL`. For authenticated
reads, set `PLUMB_SERVER_TOKEN` to a short-lived LeptosKit session access token
from that deployment. The email sign-in API sends a code through
`POST /auth/email/send`. Complete sign-in through `POST /auth/email/verify`
with `transport: "bearer"` and your second factor if required. Use the
completed response's `tokens.access_token`. Plumb sends this token over HTTPS
or to a literal loopback IP address. Requests stop after 10 seconds and
responses are capped at 4 MiB.

#### Adding `plumb` to an MCP client

Build `plumb` once (or install it onto `PATH`), then register `plumb mcp` as a
stdio MCP server. Your agent uses its own browsing tools to read sources and
calls Plumb for calibrated physics checks, case validation, resources
(`plumb://instruments`, `plumb://schema/case`, `plumb://cases`), and the
`investigate` prompt.

Claude Code:

```bash
claude mcp add --transport stdio plumb -- /path/to/plumb mcp
```

Codex:

```bash
codex mcp add plumb -- /path/to/plumb mcp
```

Generic MCP client JSON (`mcpServers`):

```json
{
  "mcpServers": {
    "plumb": {
      "command": "/path/to/plumb",
      "args": ["mcp"]
    }
  }
}
```

Pass case JSON inline to the MCP tools, up to 256 KiB. The MCP server runs up
to two engine calls at a time, with a 15-second limit per call. Engine workers
exit when the MCP server goes away. Use `example: true` for an instrument
demonstration. If all inputs stay fixed, robustness reports that the run
says nothing about robustness and omits the percentages.

Set `PLUMB_SERVER_URL` in the MCP server's `env` block to expose
`server_list_public_cases` and `server_get_case`. When you also set
`PLUMB_SERVER_TOKEN`, `server_get_case` can return private cases your account
can read. The MCP server accepts up to two concurrent HTTP requests. Case text
returned by a tool can reach your model provider.

### Local sign-in

Set `AUTH_ENCRYPTION_KEYS` through a local Monosecret provider or in the ignored `.env`. Generate a development key once from the workspace root using Bash:

```bash
(umask 077; set -o noclobber; printf 'AUTH_ENCRYPTION_KEYS=%s:%s\n' \
  "$(date +%Y-%m)" "$(openssl rand -base64 32 | tr '+/' '-_' | tr -d '=\n')" > .env)
set -a
. ./.env
set +a
cargo xtask lk -- dev --platform web
```

Open `/sign-in` for the email form. The debug server captures codes at `/_leptoskit/mail`. To serve a release locally, set `AUTH_SMTP_URL` and `AUTH_MAIL_FROM` and run `monosecret run -- cargo xtask lk -- serve`. For a local SMTP catcher, use values such as `smtp://127.0.0.1:1025` and `plumb@example.test`. The server applies migrations to `plumb.sqlite3` by default. Tests and CI use no secrets.

### Deploy to LeptosKit Cloud

Production runs one always-on `plumb-server` replica. Cloud supplies `PORT`
(3000 by default), `LEPTOSKIT_PUBLIC_ORIGIN` for sign-in and live queries,
and `DATABASE_URL=sqlite:///data/app.db`. Atlas uses `/data/atlas.sqlite3`.
Both databases share the 1 GiB volume. Keep room for SQLite journals, monitor
tile and audio growth, and back up both databases before upgrading. A release
stops the old replica before starting the new one.

Start in a clean checkout. Cloud packs untracked files too, so review
`.leptoskitignore` when adding build inputs. The worker builds the root
`Dockerfile` with the workspace toolchain and pinned CLI. It downloads and
verifies the globe sources with `cargo xtask assets` before building the web
release. The runtime needs a writable `/data` for UID 65532 and a writable
`/tmp` for disposable Atlas responses. Local databases and collected map
data stay out of the upload.

Use the pinned CLI to sign in and confirm the target account. The default
is the personal organization and the `production` environment. For a team,
pass the same `--org` slug to each project, secret and deployment command.
Create the project once with `cargo xtask lk -- cloud project create plumb`
if it does not already exist.

```bash
cargo xtask lk -- cloud login
cargo xtask lk -- cloud whoami
cargo xtask lk -- cloud project show
```

Configure a stable production key ring, SMTP URL and verified sender in
Monosecret. Resolve them together and set the corresponding Cloud secrets.
Use a separate key ring for development. Narration additionally needs
`ELEVENLABS_API_KEY` if enabled.

```bash
lk="${XDG_CACHE_HOME:-$HOME/.cache}/plumb/leptoskit-cli/$(cargo xtask lk --revision)/bin/lk"
msr --reason "Configure Plumb production sign-in" bash -es -- "$lk" <<'SH'
  : "${AUTH_ENCRYPTION_KEYS:?}" "${AUTH_SMTP_URL:?}" "${AUTH_MAIL_FROM:?}"
  for name in AUTH_ENCRYPTION_KEYS AUTH_SMTP_URL AUTH_MAIL_FROM; do
    "$1" cloud secret set "$name" --from-env "$name"
  done
SH
```

Secrets take effect on the next deployment. Review the plan, then deploy
without including the local machine name. Check the URL and readiness
reported by Cloud. The worker probes `/readyz` and `/healthz`.

```bash
cargo xtask lk -- cloud estimate
HOSTNAME='' cargo xtask lk -- cloud deploy
cargo xtask lk -- cloud status
```

### Updating LeptosKit

Run `cargo xtask lk --pin <full-commit-sha>` from the workspace root. It updates the git declarations in `Cargo.toml` and refreshes `Cargo.lock` together. All host and app manifests inherit those declarations. `cargo xtask lk --revision` prints the revision used by the wrapper and CI. The next SDK invocation installs that CLI into `${XDG_CACHE_HOME:-$HOME/.cache}/plumb/leptoskit-cli/<rev>/`.

### Atlas

`plumb-server` mounts `crates/plumb_atlas` at `/_leptoskit/services/atlas`
on the same port as the app. It migrates a separate SQLite database and
seeds the source catalogue at startup. Local development and
`cargo xtask atlas` share `.leptoskit/services/atlas/atlas.sqlite3`. A fresh
Cloud volume has no local surveys or photographs. The browser can request
GIBS imagery on demand. Collect other datasets against the intended database.

- **Source catalogue & coverage ledger:** `atlas_sources` records each dataset's publisher, licence, attribution, and terms; `atlas_coverage` records which bounding boxes and date spans have been collected.
- **Versioned features through time:** `atlas_features` stores buildings (with parsed heights and levels), roads, railways, barriers, water, land use, and named places with half-open validity intervals `[valid_from, valid_to)` and an explicit `interval_meaning` (`record_edit`, `observed_existence`, or `authoritative_effective`) so OSM edit dates are never confused with physical construction dates.
- **Terrain & imagery tiles:** `atlas_tiles` stores Copernicus GLO-30 DEM tiles on the Web Mercator Slippy Map XYZ grid (`EPSG:3857`, 256 × 256 lossless Terrarium RGB PNGs where `elevation_m = (R * 256 + G + B / 256) - 32768`) and caches NASA GIBS EPSG:4326 WMTS tiles (`250m` JPEG / `500m` PNG, 512 × 512) on first request.
- **Dated ground photos:** `atlas_ground_photos` indexes complete cut-outs by footprint and acquisition time or range. JPEG detail and overview bytes live in `atlas_tiles` under their SHA-256 addresses.
- **Dated world events:** `events_nearby` and `event_counts_by_day` report coverage for each catalogue and the requested scope. USGS supplies earthquake origin times and epicentres. NASA EONET supplies dated observations and representative hazard points. Wikipedia supplies UTC listing dates and, where unambiguous, linked-article points as place hints. Adapted Wikipedia listing text carries daily-page attribution and a [CC BY-SA 4.0 licence](https://creativecommons.org/licenses/by-sa/4.0/).
- **Indexed news:** `stored_news_for_query` and `news_summary` report links returned by GDELT DOC 2.0, distinct indexed domains, and heuristic headline clusters. Days use GDELT's first-seen timestamp. Publication totals, publication times and source independence are unknown. Summaries expose coverage gaps, say when the fuzzy match limit was reached, and identify the last included UTC day when breakdowns are capped.
- **Collection:** Collect a window deliberately with the atlas CLI before querying its events or indexed news. The public event and news operations read stored data. Atlas requests use `map-data-client/1.0`, and each source publishes rows with its coverage in one transaction. USGS and EONET coverage stops at the elapsed part of the window available in the fetched response. Use `--force true` to refresh a collection or `--offline true` to replay recorded responses without network access.
- **Raw response cache:** External HTTP responses (OpenStreetMap, Copernicus, event feeds, and news discovery) are cached outside the repository under `${XDG_CACHE_HOME:-$HOME/.cache}/plumb/atlas/`. An OpenStreetMap collection publishes its feature updates and completed survey in one transaction.

```bash
cargo xtask atlas ingest-osm --bbox -97.20,25.95,-97.12,26.03 --from 2018-01-01 --to now
cargo xtask atlas ingest-terrain --bbox 4.46,51.91,4.50,51.93 --zoom 12
cargo xtask atlas build-features --bbox -97.20,25.95,-97.12,26.03
cargo xtask atlas collect-cases
cargo xtask atlas fetch-gibs --layer VIIRS_NOAA20_CorrectedReflectance_TrueColor --date 2023-10-07 --z 0 --row 0 --col 0
cargo xtask atlas collect-events --from 2023-10-05 --to 2023-10-09T23:59:59Z --lat 31.40 --lon 34.47 --radius-km 300
cargo xtask atlas events --from 2023-10-05 --to 2023-10-09T23:59:59Z --lat 31.40 --lon 34.47 --radius-km 300
cargo xtask atlas event-timeline --from 2023-10-05 --to 2023-10-09T23:59:59Z --lat 31.40 --lon 34.47 --radius-km 300
cargo xtask atlas collect-news --query Starship --from 2026-11-12 --to 2026-11-16
cargo xtask atlas news-summary --query Starship --from 2026-11-12 --to 2026-11-16
cargo xtask atlas coverage
cargo xtask atlas export --bbox -97.20,25.95,-97.12,26.03 --as-of 2019-01-01 --out /tmp/starbase-2019.geojson
```

The October example uses the explicit UTC end timestamp from the recorded request. A date-only end includes the entire UTC day through `23:59:59.999Z`.

Run `cargo xtask atlas collect-cases` locally to prewarm imagery for the
bundled cases. It reads the dated places in `cases/`, prewarms daily NASA
GIBS tiles, collects Copernicus terrain and OpenStreetMap history, and
looks for Sentinel-2 cut-outs around the recorded dates. Sentinel-2
cut-outs require GDAL. It considers up to 35 days before and 14 days
after a recorded day so cloudy passes near the event can leave room
for clearer captures. The command caps distinct places and days, skips
undated claims, reports gaps by source, and reuses completed surveys,
stored immutable photographs and the upstream response cache on a repeat
run. Use `--db PATH` to prepare a separate Atlas database.

The web app requests imagery through the same-origin Atlas service mount.
Its map tag names the actual satellite observation or ground photograph
and marks the bundled fallback. The earlier and later photo controls
preserve the selected case time.

Feature tiles are built on first access or prewarmed with `build-features`.
`GET /features/{z}/{x}/{y}` resolves a Web Mercator z13 address to
a content-addressed `features-v1` tile in the atlas store. The immutable URL
is safe to retain and the resolver returns HTTP 404 for an address without a
completed collection. The little-endian `PLF\x01` payload has survey
rectangles and date spans, followed by classified shapes with half-open UTC
intervals, centimetre heights, delta-encoded coordinates at 0.1 µdegree
resolution, and precomputed roof triangle indices for polygons with holes.
Drawing intervals are limited to completed surveys. OSM heights without a
tag are estimated from levels or building type and carry an estimate flag.
The resolver coalesces concurrent builds and records an HTTP 422 result for a
survey revision that exceeds the tile budget. The client validates counts, roof
indices, and expanded geometry as it reads each payload.

Collect a ground photograph deliberately. Sentinel-2 and NAIP require GDAL 3
on the operator’s PATH. PDOK serves JPEG cut-outs directly.
The rectangle is west, south, east, north in WGS84 degrees. The optional
overview covers a wider rectangle from the same acquisition.

```bash
cargo xtask atlas ingest-ground --source sentinel-2 --bbox 34.43,31.37,34.51,31.44 \
  --overview 34.34,31.31,34.60,31.49 --from 2023-10-07 --to 2023-10-08 \
  --scene S2A_36RXV_20231007_0_L2A --limit 1 --max-scene-cloud 100
cargo xtask atlas ingest-ground --source pdok --bbox 4.450,51.903,4.513,51.938 \
  --overview 4.32,51.81,4.66,52.03 --from 2026-01-01 --to 2026-11-25 \
  --scene 2026 --limit 1
```

Sentinel-2 uses Earth Search and the public COG bucket. The 7 October 2023
capture was acquired at 08:31:32 UTC, with 0.23% cloud over the detail cut-out
and 1.29% over the overview. The displayed cloud
percentage counts Sentinel classification codes 8–10 over the published
rectangle. The NAIP option accepts one to four public Source Cooperative
quarter-quad IDs such as `tx_m_2509707_ne_14_060_20241014` via `--scene`. Each
quad must have the same flight day and pixel size. NAIP time of day and cloud
percentage are left unknown. PDOK is a Dutch yearly aerial mosaic provided
by Samenwerkingsverband Beeldmateriaal under CC BY 4.0. Its open WMS layer
publishes the mosaic year. The National Georegister records linked by the
2021–2026 layers give 1 January–1 June for each national mosaic. The 2026
product was flown in early spring. The record gives an acquisition window
for the dataset and the exact flight dates for the cut-out are unknown.
Uncertain dates are shown as uncertain and never rounded to a day. Choose
the sharper mosaic or the dated photograph in the demo. The source catalogue
stores the licences and the readout supplies the dataset credit.

Collection accepts up to 370 days and a 0.5° detail box or 1.2° overview box.
Earth Search filters for cloud coverage across the requested window. Atlas
reads up to 16 pages of 24 entries and 600 KB per page and rechecks the
filter locally. An incomplete catalogue walk returns an error. For
each Sentinel acquisition the shortlist keeps the highest qualifying processing
version. NAIP quarter-quads are sorted and deduplicated. The command prints
the exact retained scene IDs and reports when eligible scenes remained after
the result limit or the six raster attempts.

GDAL reads TIFF ranges through a private loopback relay. The relay allows
the two configured asset hosts, rejects redirects and uses no ambient proxy
or credentials. Each scene gets at most 256 upstream requests and 96 MiB
of reserved byte ranges, with a 16 MiB limit per range and a 90-second
deadline per GDAL subprocess. PDOK accepts one allowlisted yearly layer per
invocation. It fully decodes the two bounded JPEG responses before publishing.
A uniformly white JPEG records an unavailable cut-out with zero images.
The stored JPEG budget is 2.4 MB per capture. Publication atomically commits
the JPEGs, manifest and coverage, and rollback removes them together.
Coverage ends at the earlier of the acquisition interval's end and fetch time.

Atlas RPC operations are read-only. Operators can register a custom source
with `cargo xtask atlas register-source --file SOURCE.json`. The dated
ground readout marks where photograph edges blend into satellite context
from other acquisitions.

`GET /ground/{latitude}/{longitude}/{unix_seconds}` accepts signed integer
coordinates in units of 0.0001° and returns at most 32 nearby acquisitions.
An empty array means no photo is collected at the point.
`GET /ground-image/{sha256}` only serves existing content-addressed JPEGs.
Both endpoints validate addresses before querying and hold no upstream
fetch or write path.

Terrain and GIBS URLs revalidate with an ETag after five minutes. GIBS requests
accept the layer's published date range through today. The pull-through cache
refreshes recent imagery and bounds the size of individual responses, concurrent
requests, and total stored imagery.

### Native hosts

For a native release, set `PLUMB_SERVER_URL` to the HTTPS origin reported
by `cargo xtask lk -- cloud status` before building the app. The Wasm guest
and the host HTTP plugin use that same origin. Without it, development
builds connect to `http://localhost:3000` or `http://10.0.2.2:3000` on the
Android emulator. Browser builds use the page's origin.

`io.github.ifiokjr.plumb` is a placeholder package ID. Update it in `leptoskit.toml` and the Apple and Android host files when choosing the permanent ID. To restore the ignored Gradle wrapper JAR from the pinned CLI on a fresh checkout:

```bash
starter="$(mktemp -d)"
cargo xtask lk -- new "$starter/plumb" --name plumb
cp "$starter/plumb/android/gradle/wrapper/gradle-wrapper.jar" android/gradle/wrapper/
```

On macOS, select the Xcode SDK explicitly when building from a shell that does not already set `SDKROOT`.

```bash
SDKROOT="$(xcrun --sdk macosx --show-sdk-path)" cargo xtask lk -- build --platform macos
```

The native hosts compile the physics engine into the `engine` runtime plugin. The app's Wasm sends evaluations, ruler samples and break searches over LeptosKit's async bridge, including for bundled cases offline. Bundled cases open while their findings compute. A failed check stays uncomputed and other findings can still arrive. Superseded requests are cancelled and their replies cannot update the screen. The host reserves one slot for evaluations, one for ruler samples and two for searches. A search already inside the engine retains its slot until the call finishes.

The plugin ships with the native host. A guest bundle using it needs a host with that plugin installed. Web claims continue to use the browser worker.

| Platform  | Scaffold                   | Verification on this Mac                                           |
| --------- | -------------------------- | ------------------------------------------------------------------ |
| Web       | SSR and Wasm hydration     | Served the release build and checked the home and account routes    |
| iOS       | SwiftUI host               | Built an arm64 simulator app                                        |
| Android   | Gradle and Kotlin host     | Built and inspected an arm64 debug APK                              |
| macOS     | SwiftUI host               | Built and launched the native app                                   |
| Windows   | Win32 host                 | Build requires Windows and MSVC                                     |
| Linux     | GTK 4 host                 | GTK host checks run in Linux CI                                     |
| Extension | Chromium and Firefox popup | Built both packages and passed the Chromium popup and worker checks |
| HarmonyOS | Not started                | Experimental separate starter                                       |
