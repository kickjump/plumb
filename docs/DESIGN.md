# Plumb: an instrument for testing accounts of real events

Plumb is a simulation engine for the real world that people and AI agents use to test whether a story about an event is physically possible. Anyone can bring a theory ("the suspect ran from the market to the bridge", "the fire never reached the observatory"), test it against physics and everything uploaded about that event, and get back a graded verdict and a reenactment video that shows the working.

It never claims to find the truth. It finds **the set of accounts still standing given everything known**, with their assumptions and blind spots on show. The bet is that a truth built from far more information, and far more _visible_ information, is worth having.

## What it is made of

1. **Ingest.** Anyone uploads evidence: video, photos, screenshots, posts, news articles, satellite scenes, official statements. Each item becomes an observation: who said or recorded what, where, when, with what error.
2. **Weigh.** Each upload climbs a verification ladder against sources the uploader doesn't control (below). Reposts of one clip count as one witness. The result is a provenance profile, never "real" or "fake".
3. **Simulate.** An account becomes a scene: subjects, movements, cameras and timings on real geography. The deterministic engine runs it and reports where it breaks: "requires running 14 m/s", "the camera couldn't see that window", "filmed two hours after its caption claims".
4. **Explain.** Accounts are ranked by how much evidence contradicts them, and any account can be rendered as a reenactment video with its verdict burned in.

## Interfaces: one engine, three doors

```text
            ┌──────────────── plumb (one Rust binary) ────────────────┐
 people ──▶ │  CLI     plumb test …   plumb render …   --json          │
            │                                                         │──▶ platform API (Cloudflare)
 agents ──▶ │  MCP     plumb mcp  (stdio): same tools, same JSON       │     evidence (R2), records (D1),
            │                                                         │     public cases
            │  plumb-core: physics, geometry, checks, scene building  │
            └─────────────────────────────────────────────────────────┘
 browser ──▶ web app (three.js / MapLibre) running plumb-core as WASM
```

- **Every MCP tool is a CLI command** with the same name, inputs and JSON output. `plumb test --json` returns exactly what the `test_account` tool returns, so anything an agent did can be reproduced by hand. That is the trust story.
- **The engine runs locally; the platform holds shared evidence.** Checks and renders run on the caller's machine. The platform stores uploads, provenance results and public cases. Verdicts are reproducible offline from the same inputs and engine version.
- **One contract.** The Rust types in `crates/plumb-core/src/model.rs` define every shape: case, claim, account, evidence, verdict, comparison, scene spec, render job. JSON Schemas in `schemas/` are generated from them and TypeScript types (`src/contract.ts`) from those, and CI fails if any of them drift.

| CLI                         | MCP tool             | Does                                                          |
| --------------------------- | -------------------- | ------------------------------------------------------------- |
| `plumb case list`/`open`    | `open_case`          | Load a case: place, sources, evidence, claims, accounts       |
| `plumb evidence add <file>` | `add_evidence`       | Upload an item and get its provenance profile                 |
| `plumb test <account>`      | `test_account`       | Run the checks; returns holds, strained, breaks, unverifiable |
| `plumb compare <a> <b>…`    | `compare_accounts`   | Rank accounts by least contradicting evidence                 |
| `plumb gaps <case>`         | `blind_spots`        | When and where nothing observed the scene                     |
| `plumb render <account>`    | `render_reenactment` | MP4 from the simulated scene, verdict burned in               |

## Reenactments are rendered from the simulation

The render pipeline draws only what the engine computed: real terrain and buildings, the sun where it was, subjects moving at the speeds physics allowed, trails coloured by grade. A video model may later **restyle** a finished render (documentary look, weather, lighting). It may never add people, actions or objects the simulation does not contain.

This is the most important rule in the project. Freeform generated video of real events is the misinformation problem itself; a platform that produced convincing fake footage would be used to make fakes whatever its intent. So every render:

- carries a "Reenactment from a simulation, not footage" watermark on every frame;
- ends on a verdict card with its grade, reasons and assumptions;
- is built from a `SceneSpec` that links back to the case, account and engine version that produced it.

## Test accounts, not people

Plumb is built for the theory-tester's itch ("could it have happened like that?"), and it must be just as happy to kill a theory as to support one. Two guardrails keep that honest:

- **Subjects are roles.** Accounts describe "the suspect", "a cyclist", "the fire". The engine tests whether a role could have done something, never whether a named private person is guilty.
- **Uploaders are protected.** Location metadata is read for verification, then stripped before anything is served publicly. Live positions in active conflicts are delayed and coarsened.

## The core idea

**You cannot verify a file. You can measure how many independent things agree with it.**

A government says nothing happened in a town. Someone uploads a satellite image showing craters. Plumb can never prove that image is genuine, but it can ask: does it line up with the roads in OpenStreetMap? Do its shadows match the sun at the claimed time? Was the sky clear in the weather record? Does free radar imagery from before and after show the ground changing in between? Did NASA's fire satellites see heat there that night? Each answer is a witness. Truth is where independent witnesses agree, and Plumb's job is to make that agreement (and the gaps in it) visible.

Three rules follow, and everything else is built on them:

1. **Everything is an observation with provenance and uncertainty.** An uploaded image, a radar pass, an AIS ping, a model's detection, a government statement: all are records of _who saw what, where, when, with what error_.
2. **Independence is counted, not assumed.** Fifty reposts of one video are one witness. A model run on an uploaded image is not independent of the image. Lineage is tracked so agreement can't be faked by repetition.
3. **Every finding is reproducible.** Same inputs (by content hash) plus same engine version gives the same result, on anyone's machine. That is the trust mechanism, not reputation or authority.

## Data model

```text
Source       who or what produced data: a satellite, a camera, a person, a model, a ministry
Artifact     a file, content-addressed by SHA-256, with extracted metadata and first-seen proof
Observation  "Source S observed X at place P (± error) during interval T (± error)"
Lineage      edges between observations: derived-from, copy-of, same-sensor-as
Claim        an assertion to test: "no strike occurred in area A between t1 and t2"
Narrative    a named set of claims (the official account, the viral account, ...)
Test         a deterministic check relating observations to a claim, with stated assumptions
Finding      the result of a test: consistent / inconsistent / unverifiable, with the evidence chain
```

The prototype already has the shape of this: `Sighting` is an observation, a leg is a test, the verdict is a finding. Generalising means widening _what_ an observation can be (a raster, a ship detection, a heat anomaly) and _what_ a test can compare.

## Where data comes from

Two kinds of data, never mixed up.

**Witness layers** are pulled by Plumb from sources with known provenance and consistent coverage. They are the reference that uploads are checked against.

| Layer                                    | What it sees                                                                 | Resolution and revisit                    |
| ---------------------------------------- | ---------------------------------------------------------------------------- | ----------------------------------------- |
| Sentinel-2 (Copernicus)                  | Optical and infrared: burn scars, new roads, vegetation loss                 | 10 m, about every 5 days, needs clear sky |
| Sentinel-1 (Copernicus)                  | Radar: works through cloud and at night; detects ships and structural change | ~10–20 m, about every 6–12 days           |
| Landsat 8/9                              | Optical and thermal, long archive back to the 1980s                          | 30 m, about every 8 days                  |
| NASA FIRMS (VIIRS, MODIS)                | Thermal anomalies: fires, strikes, flaring                                   | 375 m–1 km, several passes a day          |
| VIIRS night lights (Black Marble)        | Power loss, displacement, curfews                                            | ~500 m, daily                             |
| Weather reanalysis (ERA5 via Open-Meteo) | Hourly cloud cover, wind, temperature anywhere                               | ~25 km, hourly                            |
| OpenStreetMap, Overture                  | Roads, buildings, heights, places                                            | Vector, continuously edited               |
| Global Fishing Watch                     | Vessel tracks from AIS, plus radar vessel detections                         | Global, daily                             |
| OpenSky                                  | Aircraft positions from ADS-B                                                | Global where receivers exist              |

**Claims sources** like GDELT, ACLED, news articles and government statements are _not_ witnesses. They are where narratives come from. Plumb extracts claims from them and tests the claims; it never treats a report as evidence that the reported thing happened.

**Uploads** are anything a person brings: commercial satellite images (Planet, Maxar, Airbus) with their metadata, photos and video, AIS or ADS-B logs, documents. Uploads start as unverified observations and earn weight only by agreeing with witness layers and each other.

Licensing needs checking per source before launch. Copernicus and NASA data are free to use and redistribute; commercial imagery usually is not, which shapes how uploads are stored and shared (see Risks).

## Can an upload be trusted? The verification ladder

There is no single "is this real" test. There is a ladder of checks, each cheap to run and each catching a different kind of lie. The output is an **agreement profile**, never a real/fake bit.

| Rung                  | Check                                                                                                                                                                                                                        | Catches                                              |
| --------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------- |
| 1. Integrity          | Hash on arrival; anchor the hash with a timestamp; look for earlier copies in web archives                                                                                                                                   | Backdating, silent edits after upload                |
| 2. Provenance         | Read C2PA content credentials, EXIF, satellite metadata (sensor, acquisition time, sun angles, ground sample distance)                                                                                                       | Stripped or contradictory metadata                   |
| 3. Internal physics   | Shadows vs the sun at the claimed time and place; metadata sun angles vs computed ones; ground sample distance vs the claimed satellite; ship wake geometry vs claimed speed                                                 | Wrong time, wrong place, wrong sensor                |
| 4. External agreement | Co-register against a Sentinel-2 basemap (do roads and buildings line up?); cloud cover vs weather record and same-day Sentinel; a claimed change must appear between open passes that bracket it; heat should show in FIRMS | Wrong place, wrong date, staged or composited scenes |
| 5. Recycling          | Perceptual hashes against the archive and reverse image search                                                                                                                                                               | Old images passed off as new                         |
| 6. Synthetic signals  | Generated-image and manipulation detectors                                                                                                                                                                                   | Some fakes. Weakest rung: never decisive alone       |

Rungs 3 and 4 are where Plumb is different from a metadata checker, and they reuse what the prototype already does. The sun model that dates the viral clip's shadows also checks that a satellite image's shadows match the acquisition time in its metadata. A few more physics checks are cheap and hard to fool:

- **Ship wakes.** A ship's Kelvin wake has a fixed 19.5° half-angle, and the spacing of its transverse waves is λ = 2πv²/g. Measure the spacing in an optical image and you get the ship's speed, independent of anything it broadcasts. AIS says 2 knots, wake says 14: one of them is lying.
- **Bracketing.** Damage visible in an upload dated Tuesday must be absent in the radar pass before Tuesday and present in the one after. If it was already there the week before, the date is wrong.
- **Coverage-aware clouds.** An upload showing a clear sky over a city that the weather record and two satellites saw under full cloud at that hour needs explaining.

## Blind spots are a first-class view

The most honest thing Plumb can show is **when nobody was looking**. Every satellite pass, fire-detection overpass and receiver window is a tick on the time tape for the area of interest. Gaps are shaded.

A claim that falls inside a blind spot is _unverifiable_, not true and not false. "No open sensor observed this district between Tuesday 09:40 and Thursday 10:12" is itself a finding, and often the most important one, because it is where a narrative has room to hide. This extends the prototype's tape: today it shows one case's sightings; it becomes the coverage of every witness layer over a place.

## Worked example: ships

AIS is self-reported, so it can be switched off or spoofed. Radar isn't, so the two can be played against each other:

- **Physics on the track.** Apply the movement model to vessels: implied speed beyond what the vessel class can do, position jumps, positions on land, the tell-tale circles of spoofed tracks.
- **Radar against AIS.** A Sentinel-1 detection with no AIS vessel nearby is a _dark vessel_. An AIS position with no radar return in a clear scene is a _spoof suspect_.
- **Optical.** Wakes give speed and heading; length gives a size class to compare with the broadcast identity.

Uploads fit naturally: someone brings an AIS log or a high-resolution image of a strait, and Plumb lines it up against the radar passes and public tracks for the same hours.

## Worked example: "nothing happened here"

The investigator draws an area and a date range. Plumb pulls every open pass over it and runs change detection:

- Radar coherence and backscatter change for structural damage.
- A burn index from Sentinel-2 (dNBR) for fire scars.
- FIRMS thermal anomalies for fires and strikes.
- Night-light drops for power loss and displacement.

It shows the coverage tape, a before/after swipe, and a change heatmap, then lets the official narrative's claims be tested against them. The limits are stated on screen: 10 m pixels can't see a single destroyed car, radar change can also mean construction, and clouds hide optical evidence for days.

## Models

Three kinds of model, with very different jobs.

1. **The physics engine** is Plumb's own: deterministic code for movement, sun, sound, wakes and co-registration. It produces tests and findings.
2. **Perception models** find things in pixels: ships in radar, damaged buildings, vehicles, burn scars. Their outputs are observations whose source is "model M, version V", carrying that model's _measured_ error rates. They are witnesses like any other, and never independent of the image they ran on.
3. **Language models** extract claims from articles and statements into structured where/when/what, translate, propose hypotheses, and explain findings. They never assert facts. They only see the computed fact sheet, exactly as the prototype's ask box does.

The prototype already showed why that last rule matters: a model rewrote "266 s" as "2.66 s". Numbers come from the engine, words from the model.

**Built-in models** are open-weight and run through ONNX Runtime, on the server for heavy rasters or in the browser via WebGPU for interactive work.

**Bring-your-own models** follow a small contract:

- A manifest declaring the model's inputs (bands, ground sample distance, video) and outputs (observations in Plumb's schema).
- Packaging as an ONNX file or a container exposing an HTTP endpoint.
- A run against a public benchmark set before its outputs carry weight, so every detection is shown with that model's measured precision and recall.

Language models stay as they are now: any OpenAI-compatible endpoint, local or hosted.

**Claim extraction** is the bridge between news and physics. Paste a ministry statement; a language model drafts claims ("no military activity in the port between 3 and 5 June"); a person confirms or edits them; the engine tests them against the witness layers.

## Narratives and competing hypotheses

"What is the truth?" becomes "which account survives the evidence?". Plumb uses Analysis of Competing Hypotheses: a matrix of evidence against narratives, where each cell is consistent, inconsistent or not applicable. The method favours the narrative with the _least inconsistent evidence_, weighted by each witness's quality and independence, rather than the one with the most supporting evidence. Supporting evidence is cheap to produce; disconfirming evidence is what separates accounts.

On screen, the matrix sits beside the map: click a cell and the map shows the thread, ring or change heatmap behind it.

## Trust, tamper evidence and Solana

Plumb's trust model works without a blockchain. Content-addressed storage plus reproducible tests is the core. Solana adds two things, cheaply:

- **Proof of existence.** Every hour, build a Merkle tree of the hashes of new artifacts and findings, and write the root to Solana with a tiny program. Anyone can then prove a file existed, unaltered, by that time. That defeats the "you faked it afterwards" rebuttal and backdated uploads alike.
- **Signed findings.** Investigators sign findings with a wallet key. Reputation accrues to keys whose findings hold up under re-running and later evidence.

Two things it should never do: put content or personal data on-chain, or let tokens vote on what is true. Truth by stake rewards whoever can afford the most stake.

## Architecture

```text
crates/plumb-core    pure Rust: geo, movement, sun, sound, street graph, fire checks,
                     account evaluation, blind spots, scene building. No I/O.
crates/plumb-cli     the `plumb` binary: clap CLI and `plumb mcp` (stdio MCP server)
crates/plumb-wasm    plumb-core for the browser
platform/            Cloudflare Worker: evidence API on R2 (objects by SHA-256) and D1 (records)
render/              SceneSpec → frames (headless Chromium, three.js/MapLibre) → MP4 (ffmpeg)
src/                 the web app: the investigation surface and the render page
cases/               bundled cases in the contract format
schemas/             generated JSON Schemas, the contract every part speaks
```

- **One engine, every runtime.** The finding you see while dragging a pin is computed by the same code that the CLI, the MCP server and the published verdict use, which is what makes "re-run it yourself" real.
- **Rasters stay cloud-native.** Witness imagery is read as Cloud-Optimised GeoTIFFs straight from public STAC catalogues; Plumb stores derived products and hashes, not copies of the archive.
- **Later:** perception models through ONNX or containers, Solana anchoring of hashes, and a Flutter capture app that signs footage at the moment it is recorded.

## Risks to design for from day one

- **People's safety.** Near-real-time positions of people, units or convoys can get people killed. Live military positions should be delayed or coarsened by default, and uploaders' identities and location metadata must never leak: strip EXIF and identifying detail from anything published, and keep originals sealed.
- **Poisoning.** State actors will upload fakes and coordinate fake corroboration. Lineage-based independence, reproducible tests and key reputation are the defence; so is preferring witness layers that nobody in the dispute controls.
- **Licensing.** Most commercial imagery can't be redistributed. Plumb should store hashes and derived findings, and let the owner decide whether raw pixels are shared.
- **Harmful content.** Conflict footage includes graphic and illegal material. Moderation, blurring by default and a takedown process are needed before uploads open.
- **Overclaiming.** Every finding carries its assumptions and its blind spots. Plumb says "inconsistent with the radar passes of 3 and 9 June under these assumptions", never "the truth".

## Build order

Done: the web app with a street case (Binnenrotte, fictional) and a real wildfire (the 2020 Bobcat Fire) graded against satellites.

This round:

1. **Contract.** Rust model types, generated schemas and TypeScript types, both cases exported to the contract, CI.
2. **plumb-core.** Port the physics and checks to Rust with parity tests against the TypeScript engine; account evaluation, comparison and blind spots.
3. **plumb CLI + MCP.** The commands and tools above, local cases, `--api` for the platform.
4. **Platform.** Evidence upload with integrity and metadata rungs, cases and claims, on Cloudflare.
5. **Reenactment renderer.** SceneSpec to MP4, watermarked, with the stylise hook defined but no provider.
6. **WASM.** plumb-core in the browser, parity-tested; switching the web app over follows.

Next: verification rungs 3 to 6 on uploads, URL ingest of posts and articles with language-model claim extraction (human-confirmed), video-model providers for restyling, maritime, Solana anchoring, the capture app.
