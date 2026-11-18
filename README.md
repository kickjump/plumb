# Plumb

![Plumb: the Bobcat Fire's satellite-seen spread over 3D terrain near Mount Wilson](docs/bobcat.jpg)

**Is the story plumb?** Plumb tests claims about real-world events against the things that can't lie: satellites, terrain, streets, the sun, the speed of sound and the limits of the human body.

Plumb has two cases. Open `/?case=bobcat` (the default) or `/?case=binnenrotte`.

## The Bobcat Fire (real data)

A 3D forensic view of the 2020 Bobcat Fire in the San Gabriel Mountains, built from public sources only and snapshotted so every finding is reproducible:

- **Spread over time.** NASA's [FEDS](https://earth-information-system.github.io/fireatlas/) traces the fire from VIIRS satellite passes every ~12 hours. Each spot on the ground is coloured by the pass that first saw it burnt: embers along the newest edge, then char, then ash, with daily spread lines between.
- **Blind spots stay visible.** Between passes nobody knows where the edge was. Ground the _next_ pass will show burnt is hatched, never animated as if we knew.
- **Hot spots at true size.** Each VIIRS detection is draped on the slope as the 375 m square it really is, so the resolution limit is obvious.
- **Claims against witnesses.** Reported start time and place, acreage figures and "within 500 feet of Mount Wilson Observatory" are tested against the satellite record and graded _holds_, _strained_ or _breaks_, with the reason.
- **Terrain, trees, wind, weather.** Real elevation, stylised forest and chaparral placed by slope, aspect and height, ERA5 wind streaks and hourly weather at the playhead.
- **2D/3D, probe, timeline.** Flatten the relief into a hillshaded map, hover anywhere for elevation, slope and when it burned, and scrub or play the timeline with charts and key events.

The look is inspired by Dilum Sanjaya's FireTrace prototype (a fictional incident); its source is not public, so this is a fresh implementation on real data.

## The Binnenrotte blast (training case)

![Plumb: threads, rings and a reachability bloom over Rotterdam](docs/plumb.png)

Every piece of evidence becomes geometry on a real 3D map:

- **Sightings → threads.** Each claimed movement is a thread strung between two plumb-bob pins. It is routed over the real street network and tested against how fast a body (or bike, or train) can go. Spare time makes it hang slack; a demanding pace pulls it straight; at the human limit it hums; past it, it snaps and the halves swing.
- **Flash-to-bang → rings.** The delay between seeing and hearing an explosion fixes the camera's distance from it. Two cameras cross at the source.
- **Shadows → a clock.** The direction of shadows in footage, run backwards through the sun's position, says when it was really filmed.
- **Time → bloom.** Pick a pin and the streets light up outward in arrival-time order at a walk, jog or run, slowed by crowds.
- **Crowds → friction.** Density slows movement per Weidmann's pedestrian fundamental diagram.

Drag pins to move a claim, drag knobs on the time tape to re-time it, switch evidence off to find the version of events that holds. The verdict updates live. A link captures your edits so someone else sees the same threads.

A bring-your-own-model box (any OpenAI-compatible endpoint: Ollama, OpenRouter, LM Studio) answers questions. The engine computes; the model only narrates a fact sheet of computed results and is told never to exceed them.

The bundled case, _The Binnenrotte blast_, is a **fictional training scenario** on real Rotterdam streets.

## The `plumb` command and MCP server

One Rust binary tests accounts from the terminal and serves the same tools to AI agents. Every command prints, with `--json`, exactly what the matching MCP tool returns, so anything an agent did can be reproduced by hand.

```bash
cargo install --path crates/plumb-cli
plumb case list
plumb test binnenrotte/viral          # BREAKS: 1.3 km in 90 s needs 14.2 m/s
plumb compare binnenrotte             # police account first, viral clip last
plumb gaps bobcat                     # when nobody was observing
plumb scene binnenrotte/viral         # the reenactment SceneSpec
plumb evidence add clip.mp4 --case binnenrotte
```

Give an agent the tools (Claude Code shown; any MCP client works):

```bash
claude mcp add plumb -- plumb mcp --cases /path/to/plumb/cases
```

| Tool                 | Does                                                                     |
| -------------------- | ------------------------------------------------------------------------ |
| `list_cases`         | Cases and their accounts                                                 |
| `open_case`          | Place, window, sources, evidence, claims                                 |
| `test_account`       | Grade an account, existing or written by the agent, against the evidence |
| `compare_accounts`   | Rank competing accounts by least contradicting evidence                  |
| `blind_spots`        | Periods nothing observed                                                 |
| `build_scene`        | The reenactment scene: only what the simulation contains                 |
| `add_evidence`       | Store a file by hash locally, or upload it to the platform (`--api`)     |
| `render_reenactment` | Watermarked MP4 with the verdict card (needs the renderer)               |

Cases are also exposed as resources at `plumb://cases/{id}`.

## Reenactments

`plumb render` turns a tested account into an MP4 drawn only from the simulation: subjects move along the routes the engine computed, each leg coloured by its grade, claims appear as pins when they were made, and the video ends on the verdict card. Every frame carries the watermark "Reenactment from a simulation, not footage".

```bash
plumb render binnenrotte/viral -o viral.mp4   # 31 s, 1080p, 30 fps
plumb scene bobcat/reported > scene.json      # the SceneSpec, for any other renderer
```

The renderer (`render/render.ts`) builds `render.html`, steps headless Chromium through every frame at exact times and encodes with ffmpeg; the same spec and frame always give the same pixels. Street cases use MapLibre; the wildfire uses the same three.js scene as the investigation view. Video models may only restyle a finished render: the `Stylizer` interface exists, with no providers yet.

Needs Node, ffmpeg and Playwright's Chromium (`pnpm exec playwright install chromium`, or point `PLUMB_CHROMIUM` at an existing build).

## Run it

```bash
pnpm install
pnpm dev
```

Then open http://localhost:5173. The map tiles come from [OpenFreeMap](https://openfreemap.org) (no key). For the model box, a local [Ollama](https://ollama.com) works out of the box; Plumb lists the endpoint's models and picks one.

```bash
pnpm test     # physics, routing and the case's verdicts
pnpm check    # strict TypeScript
pnpm build    # production bundle in dist/
pnpm streets  # re-fetch the street graph from OpenStreetMap (Overpass)
pnpm incident # re-snapshot the Bobcat Fire (FEDS, terrain, OSM, ERA5)
pnpm test:render  # renderer determinism and an MP4 smoke test (Chromium, ffmpeg)
```

`pnpm incident` caches every JSON response in `scripts/.cache/`, so re-running it to tweak the output never re-queries rate-limited services. Set `OVERPASS` to use an Overpass mirror.

## How it fits together

| Path                         | What it does                                                                            |
| ---------------------------- | --------------------------------------------------------------------------------------- |
| `src/physics/movement.ts`    | Speed limits per mode, tension grading, Weidmann crowd slow-down                        |
| `src/physics/sun.ts`         | NOAA solar position and shadow chronolocation                                           |
| `src/physics/sound.ts`       | Speed of sound and flash-to-bang distance bands                                         |
| `src/graph.ts`               | Compact street graph and Dijkstra                                                       |
| `src/analysis.ts`            | Turns a case file into legs, rings, shadow windows and crowd effects                    |
| `src/case.ts`                | The case model and the fictional training case                                          |
| `src/map/bloom-layer.ts`     | WebGL custom layer that grows reachability along streets with a glowing wavefront       |
| `src/ui/threads.ts`          | Canvas overlay with spring-sag threads, humming strained threads, swinging snapped ones |
| `src/facts.ts`               | The fact sheet a language model is allowed to reason over                               |
| `scripts/fetch-streets.ts`   | Builds `public/data/*.streets.json` from OpenStreetMap                                  |
| `crates/plumb-core/`         | The Rust engine: contract types, physics, routing, checks, verdicts, scenes             |
| `crates/plumb-cli/`          | The `plumb` binary: CLI and MCP server                                                  |
| `cases/`, `schemas/`         | Cases in the contract format, and the generated JSON Schemas                            |
| `scripts/fetch-incident.ts`  | Snapshots the Bobcat Fire into `public/data/bobcat/`                                    |
| `src/incident/data.ts`       | The incident file format, its validation and FEDS pass times                            |
| `src/incident/arrival.ts`    | Rasterises perimeters into "first seen burnt" steps                                     |
| `src/incident/findings.ts`   | Key events, claim checks and which places the fire reached                              |
| `src/incident/vegetation.ts` | Deterministic tree placement from slope, aspect and elevation                           |
| `src/incident/scene/`        | three.js terrain, forest, fire line, wind and labels                                    |
| `src/incident/ui/`           | Sidebar (layers, claims, places, sources) and the timeline with charts                  |

## Honest limits

For the Bobcat Fire:

- **Pass times** are estimated from FEDS's half-day labels to about ±1 hour.
- **Satellite outlines run large.** 375 m pixels count the whole pixel as burnt, so official acreage sits 16 to 17% below the outline.
- **Trees are drawn, not surveyed.** Forest and chaparral come from slope, aspect and elevation, not a vegetation map.
- **Wind** is ERA5 reanalysis on a coarse grid; it misses canyon-scale gusts.

For the Binnenrotte blast:

- **Movement** uses a fit, untrained adult's all-out pace and urban averages for wheels. It knows nothing about traffic lights, timetables or fences beyond what OpenStreetMap encodes.
- **Crowds** use a model calibrated on walkers, which is optimistic for anyone running.
- **Shadows** assume a vertical caster on level ground; the measured bearing is typed in, not extracted from video yet.
- **Structural physics** (could this building have collapsed like that?) is deliberately absent. Credible answers need engineering-grade models and data; a toy model would produce confident, wrong verdicts that are easy to misuse.

Every finding is "consistent / inconsistent under these assumptions", never "the truth".
