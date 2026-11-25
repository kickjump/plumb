# Plumb design direction

Two prototypes, both single files with no network requests and no photographs inside them, open in any browser:

- [`prototype/index.html`](prototype/index.html) is the **structure and the flows**: all 40 screens and states, in an earlier flat "paper and ink" look. The bar at the top jumps between them, switches between 390×844 and 1440×900, and toggles night, reduced motion and the sun. `[` and `]` step through the screens.
- [`prototype/hand-drawn.html`](prototype/hand-drawn.html) is **the look**: the key screens (first run, home, case, try to break it, after a push, chart, place, key, other explanations, the system-font fallback, dark paper) drawn by hand. The bar at the top jumps between them; add `&dark` to the address for dark paper. Its globe backdrops are renders of Plumb's photoreal globe that are **not stored in git**: see [The prototype's globe backdrops](#the-prototypes-globe-backdrops). Without them it draws a plain stand-in Earth, so every screen still works.

**Structure and flows come from `index.html`. The look comes from `hand-drawn.html`. Where they differ, the hand-drawn file wins**, and this document describes the hand-drawn look. A screen that exists only in `index.html` is built with that screen's structure and this document's visual system.

Every number in both is **illustrative sample data**. `index.html` uses **Larkmoor**, a fictional festival in a fictional valley; `hand-drawn.html` uses the **Kestrel 4 launch from Saltmarsh Point**, a fictional rocket launch. Their people, places, sources and records do not exist.

## Where the prototype is wrong

`prototype/hand-drawn.html` is the look, but it is a prototype, and it is wrong in six places. **These rules override the prototype, and any passage of this document that describes it differently, wherever they differ.** Copy the rules, not the mistakes. Each item says whether the prototype has been corrected.

1. **One bob.** The large plumb bob on the claim screen is the same bob that hangs from the rod on the case screen, drawn bigger: a peg, a string, a weight. No hatched swing wedge, and no second arc that reads as a stray string. The weight always hangs in line with its own string. Its lean is a measure, not a pose: zero when none of the limit is used, at the limit tick when all of it is used, and past the tick (up to a fixed maximum) when the claim breaks, in proportion to how far past it is. "Can't tell" is the same bob drawn in a dashed line, hanging plumb. One short sentence under it says in words what the lean is showing, on every screen size. *Not corrected in the prototype: it still draws the swing wedge and the arc beyond the tick, and a breaking claim hangs at one fixed lean instead of in proportion to how far past the limit it is.*
2. **Verdicts come from the engine.** Where each verdict starts and ends on a dial is whatever the physics engine computes for that claim, including its own uncertainty. The design never draws zone boundaries of its own. The sample numbers in the prototype break this: they call a result 1 second late "Breaks" while stating that the calculation is only good to plus or minus 3 seconds. A result inside the stated uncertainty is never "Breaks" and never "Holds". *Not corrected in the prototype: its zones are hard-coded sample numbers.*
3. **A preset lands where it says.** A preset that promises the break point puts the dial exactly on the computed threshold and shows that number. The prototype's "First break 790 kN" beside a stated threshold of 795 kN is the mistake to avoid. *Corrected in the prototype: "First break" now lands on 795 kN.*
4. **Verdict colours mean verdicts.** The three verdict inks are used for verdicts and nothing else. The sun symbol on the place screen is drawn in plain ink. *Corrected in the prototype: both sun symbols (the sunrise mark on the time strip and the sun above the minute on show) are plain ink.*
5. **A marker swipe is a marker pass.** The colour behind a verdict word has uneven, tapered ends and slightly streaked ink, as one pass of a wide marker; never two flat offset rectangles. *Not corrected in the prototype: its swipes are still offset rectangles.*
6. **No hole above a fold.** A sheet never leaves blank paper above a "more below" cue when the next block would fit; and a chart's gridlines sit exactly on its labelled ticks. *Half corrected in the prototype: the chart's gridlines now sit on the labelled ticks (100 and 140 km; 140, 160 and 180 s); a sheet can still leave a gap above its cue.*

## The prototype's globe backdrops

Photographs and renders never go into git, and `hand-drawn.html` contains no image at all. It draws three globe backdrops, and each one is a file it loads from `prototype/backdrops/` (a git-ignored folder you create) when that file exists:

| File | Size | Used by |
| --- | --- | --- |
| `disc.jpg` | 1200×900 | the whole-Earth view behind home, case, place, key and the rest; every mark is placed in this picture's own pixels |
| `limb.jpg` | 1200×900 | the dawn limb behind the claim screens |
| `night.jpg` | 360×240 | the night tile in the key |

**Using them.** Open `prototype/hand-drawn.html#home&photos`. The `&photos` flag is what makes the page look for the three files: a browser logs every missing file as a failed load, and a page cannot look for a file quietly, so by default the page makes no request at all. A file that is missing, or is not the size above, is replaced by a stand-in drawn in code. The stand-in is deliberately plain: a flat-shaded sphere with a graticule and an atmosphere rim for the disc and night views, and a horizon band with a low sun for the limb, each captioned "drawn in code: no photograph". Every mark, label, card and control sits in the same place on it, so a screen can be reviewed without the photographs.

**Where the approved ones are.** The renders the look was approved with came from an earlier build of Plumb's renderer, and **the current renderer cannot reproduce them**: it draws the oceans darker, and its sun and night lights differ (the numbers are below). So the three approved files are attached to a comment on https://github.com/ifiokjr/plumb/pull/27. Download them into `design/prototype/backdrops/` as `disc.jpg`, `limb.jpg` and `night.jpg`.

**Making near equivalents with the project's renderer.** From the repository root, after `cargo xtask assets`, on a machine with a native GPU adapter:

```sh
mkdir -p design/prototype/backdrops && cd design/prototype/backdrops
snap() { cargo run --release -p plumb_globe --example snapshot -- "$@"; }
snap disc.png  20.5 -84 18850 2025-06-12T17:30:00Z 1200 900 high
snap limb.png  28   -81 60    2025-06-12T09:55:00Z 1200 900 high 58.5 82
snap night.png 36   -82 120   2025-06-12T03:00:00Z 360  240 high 0 0
for n in disc limb night; do magick $n.png -quality 90 $n.jpg && rm $n.png; done
```

The arguments are latitude, longitude, altitude in km, UTC time, width, height, quality, then heading and tilt in degrees. The `disc` command was fitted to the approved picture: the disc has the same outline to the pixel and the coastlines agree to about 2 px, so every mark stays on its place. The commands were run and compared with the approved files (3 px blur, normalised RMS difference, 0 is identical): disc 0.039, limb 0.050, night 0.14. The disc differs mainly in its oceans, which the current renderer draws darker (rendered by the build just before the imagery calibration in #15, the same command comes to 0.009, as close as the fit gets). The limb's sun is a small white dot where the approved one is a large orange ellipse, and the night lights are a different patch of Earth. So `limb.jpg` and `night.jpg` made this way are the same kind of picture, not the same picture, and only the attached files look exactly like the approved captures.

## The idea

Plumb is a surveyor's instrument for stories. A plumb bob is how builders have checked "is this true?" for four thousand years: hang a weight on a line and see whether the wall agrees with gravity. Plumb hangs a reported event on the real world, at the moment it happened, and lets gravity, distance, time and evidence pull on it. It never says *false*. It says *this hangs true*, *this leans*, or *this falls*, gives the reason, and hands you the dials. You either learn why it holds, or you find where the real uncertainty is.

### Principles

1. **The world is the page.** A photoreal globe is always there, and every claim has a place on it. Close in, it becomes the place itself. Paper slips lie over it and never replace it.
2. **Every case has a moment.** A place without a time is half a fact. The moment and the age of everything drawn are always on screen, and a gap in the record is drawn as a gap.
3. **Hand over the dials, not the verdict.** Every finding comes with the assumptions it rests on, as controls you can push. A verdict only means something if you could have moved it.
4. **Measure distance, not belief.** Plumb reports how far reality had to be pushed, never a percentage chance of truth.
5. **What we don't know is content.** Unknowns, gaps and the evidence that would settle a question are shown as prominently as the findings.

### How it fits together

A **case** is a place, a moment and a few claims. Everything new hangs on those three. **Time** is the moment, made into a control. The **living map** is the place, seen up close at that moment, with every layer sourced. **Wider questions** become claims of one of three shapes, so they get the same verdicts and dials. The **analyst** (Plumb's or your own agent) drafts a case, and a person turns a draft into a finding by opening its sources. A **walkthrough** is a case played back stop by stop, and an exported video carries the case's honesty with it. A **hard subject** is the same product with more care in the words. There is still one omnibox, one globe, one sheet and four verdicts.

## The look: the marked photograph

A real photograph of the Earth sits behind everything, and Plumb marks it up like an investigator marking a print: taped paper slips, ink stems pinned to exact spots, a marker swipe on each verdict word. **The hand is loose; the numbers are exact.** Colour belongs to verdicts alone, so a sceptic can always tell what Plumb claims from what it only shows.

- **The Earth is never drawn.** It stays a photograph (the GPU globe, real imagery up close). Only what Plumb adds is ink.
- **Everything Plumb adds is ink on paper**: slips, tags, rulers, stems and plumb bobs, by one steady hand, so the investigation visibly sits on top of the evidence.
- **Credible before charming.** Cases include events in which people died. The hand is a surveyor's, not a doodler's: no stars, no squiggles, no motion lines, no jokes in the margins.

Rejected along the way: **mission control** (dark telemetry over a dark globe: the look everyone ships, and it turns "Breaks" into an alarm); an **evidence board** (cork and red string is the visual language of conspiracy content); and **a drawn globe** (a cartoon Earth would make the evidence itself look made up).

## Information architecture

```
Globe (always) ── moment stamp (on any case) ──► Time: hours · years · compare two dates
├── Omnibox ── ask, paste, or a wide question ──► Working (sorts it into claims) ──► Case
│                                     ├── Claims ──► Claim: Physics · Evidence · Precedent
│                                     ├── Other explanations (matrix) · Unknowns
│                                     ├── Place (photo · plan) ──► Layers ──► Sources and licences
│                                     ├── Analyst log (drafts) · Walkthrough ──► Edit · Export video
│                                     └── Content note (hard cases, before anything else)
├── Sheet: Continue · Try asking · Near you · Clips
├── Locate ──► Around me (field mode): instruments · asked near you
├── Clips ──► Clip ──► Case
└── Avatar ──► Profile · Sign in · Settings (Appearance · Motion · Analyst: Plumb's, your agent, or none)
```

**Phone.** No tab bar: a search field at the top, a paper slip at the bottom, a locate button. Field mode is the globe zoomed to you; the place is the globe zoomed to a case. Back always goes up one level of the tree, never through history. Detents: `peek` (196 px), `half` (54%), `tall` (64%, claims) and `full`, changed by tapping the grab mark.

**Desktop and web at 760 px and wider.** The sheet becomes a slip about 450 px wide docked left, inset 24, with the omnibox inside its top; the matrix widens it to 620. The globe frames its focus in the uncovered area, where the moment stamp, the key and the tags sit. Map controls float bottom-right. `Enter` submits, arrows nudge a focused dial or tape, `Esc` goes back.

**Extension** (a 360 px popup) and **share sheet**: the page, the claims found on it, a collection picker, **Clip**. No case work happens there. **HarmonyOS** draws no vectors: the same tree, text-first (see the end).

## Visual system

All values are copy-ready. Contrast is WCAG 2.x against the surface the token sits on. Define the colours as Tailwind theme colours (`bg-paper`, `text-holds-text`) and the pens and lettering as constants beside the drawing code.

### Pens

Three weights and no others.

| Token | px | Draws |
|---|---|---|
| `pen-sheet` | 2.6 | The edge of a slip or sheet, a heading's underline rod |
| `pen-control` | 1.8 | Buttons, inputs, rings, the dial ruler, the bob's outline, icons |
| `pen-note` | 1.2 | Tags, ticks, stems, the plumb line, hatching, dividers, crosses |

**Construction rules.**

- **Roughness** 0.7 to 1 for everything Plumb draws (bobs 0.7, dial 0.9, controls and charts 1.0), not the library default 1.1. Measurements stay exact because points are placed exactly and only the stroke wobbles.
- **Drift, not jitter.** A long line drifts about 1 px every 40 to 60 px, as one slow sine along its length (`amp` 1.3 × roughness, a sample every 46 px), then a Catmull-Rom curve through the samples. A 600 px rule bows like a real stroke and never buzzes.
- **One pass.** Edges, inputs, buttons and tags take a single stroke. The library's second pass reads as double weight at these sizes; the only second line is a sheet's lifted corner (below). Circles keep a faint second pass at `pen-note`, 40 to 45% opacity.
- **Taper.** Rods, peg bars, underlines, the check tick and computed paths use the tapered pen (swelling from about 0.45× to 1.1× its width), drawn as a filled outline.
- **Dashes** are cut from one drifting baseline as short straight lines (7 on, 5 off for edges; 3 on, 3.5 off for the plumb line), never a dashed stroke on a jittered path.
- **Seeded.** Every mark has a stable seed from its id and size, so the same screen draws the same way every time and a redraw never shimmers.
- **Fills sit off their outline.** A flat fill is registered 0.5 to 1 px off (`reg` about [0.8, 0.6]); on an ink button, [1.8, 1.4]. Its long edges drift too.

### Colour

Ink on paper, except **verdict ink**, which goes only on swipes, rings, the bob and computed paths.

**Light paper (default)**

| Token | Hex | Role | Contrast |
|---|---|---|---|
| `paper` | `#FFFAF0` | Every slip, sheet, tag, button and input fill | — |
| `ink` | `#34283F` | Sentences, outlines, lettering, the primary button | 13.3 on paper |
| `muted` | `#5D5063` | Notes, metadata, scale labels, hatching, the grab mark | 7.2 on paper |
| `rule` | `#CFC4B4` | Quiet separators inside a tag (decorative) | 1.7 |
| `sel` | `#EADCC0` | The chosen preset or tab: a pencil tint, never a heavier outline | ink 10.2 on it |
| `tape` | `#EFE4CC` | Tape holding a site plan to the photograph, at 92% | ink 10.9 on it |
| `holds` | `#7FA8D1` | Holds swipe, ring, bob, path | — |
| `strained` | `#F2C94C` | Strained swipe, ring, bob, path | — |
| `breaks` | `#F08566` | Breaks swipe, ring, bob, path | — |
| `swipe-ink` | `#2A2033` | Lettering on a swipe | 6.2 / 9.8 / 6.1 on holds / strained / breaks |
| `holds-text` | `#2F5F8F` | The word Holds in a sentence | 6.4 on paper |
| `strained-text` | `#7A5A00` | The word Strained in a sentence | 6.1 |
| `breaks-text` | `#A63A1E` | The word Breaks in a sentence | 6.2 |
| `casing` | `#1B1622` | The dark edge under every mark on the globe | 17.0 for `mark` |
| `mark` | `#FFFAF0` | Paper ink on the globe: reported paths, stems, crosses, labels | 17.0 on casing |
| `space` | `#EFE8F0` | Words set straight on black space | 17.5 on black |

**Dark paper** (Profile → Appearance; one tap, offered after sunset in field mode; paper stays the default and does not follow the system setting): only these change.

| Token | Hex | Contrast | | Token | Hex | Contrast |
|---|---|---|---|---|---|---|
| `paper` | `#2B2630` | — | | `holds` | `#8DB5DC` | swipe-ink 7.9 |
| `ink` | `#F1E8D8` | 12.1 | | `strained` | `#F2CD5C` | 11.0 |
| `muted` | `#BCB0BF` | 7.1 | | `breaks` | `#F2916F` | 7.3 |
| `rule` | `#4D4552` | 1.6 | | `holds-text` | `#A9C8E8` | 8.5 |
| `sel` | `#4A4053` | ink 8.0 | | `strained-text` | `#F2D27A` | 10.0 |
| `tape` | `#5A5044` | ink 6.5 | | `breaks-text` | `#F6A58C` | 7.5 |
| `swipe-ink` | `#211A27` | 7.3 to 11.0 | | `casing`, `mark`, `space` | unchanged | |

**Rules.**

- **Colour is for the four verdicts.** Evidence, axes, labels, tags, the moment and the analyst stay ink or paper. Nothing else is blue, yellow or coral. **Can't tell has no colour**: paper, with a dashed ink edge.
- **A verdict always has a word and a bob shape**, so colour never carries meaning alone.
- **Your push is never laid flat.** Anything the reader moved (a pushed verdict, bob, path, the dial pointer while pushed) is **hatched or dashed** in the verdict ink, and its lettering gets a `paper` halo (a stroke 3.4 px wider than the nib, 90%). Solid verdict ink means Plumb computed it.
- **Set aside, never faded.** A row that doesn't count (a filtered-out case, evidence that tells nothing apart) turns `muted` and says why. Opacity never sets text aside; it is only for a pen's faint second pass, the lifted corner, dividers and grid lines.
- The verdict inks are marker inks, the same set on paper and on the globe; on dark paper they are lifted slightly so a swipe still reads as ink, not glow.

### Type: two voices, no font files

| Voice | Sizes | Used for |
|---|---|---|
| **Hand lettering**, baked into paths | 24 to 28 headings (22 on phone), verdict words, readouts 24 to 32, globe and plan labels 14 to 16, numbers in claim circles | Things Plumb names or measures |
| **System font** (`-apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, system-ui, sans-serif`) | 15 sentence, 14 label (500), 13 note | Every sentence, label and control |

Nothing is smaller than 13. No third voice. Weight 600 for a claim title and a bold term; tabular figures on the web.

**Lettering construction.** Glyph outlines of SkribbleNotoSketch (SIL OFL) are baked into SVG path data at build time (`glyphs.json`: `{ upm, asc, desc, g: { char: [[advance, d], alt1, alt2] } }`). Each letter picks one of its three drawings from a seed, so a repeated letter never looks stamped. Set it **condensed to 0.92, slanted 0.065 (about 4°), tracked −10 units**, then stroke the outline in its own colour with a **nib** of `size × 0.058` (24 and up), `× 0.056` (18 to 23) or `× 0.05` (below 18), so a 14 px label still reads as ink. Wrap by measured advances; never leave one word alone on the last line. Every lettered word is `role="img"` with an `aria-label` of its text (or `aria-hidden` when a label sits beside it). **Fallback**: a script outside the baked set renders in the system font at 600, `0.84 × size`, with the same colour and halo; the *System font* screen in the prototype proves the hierarchy holds without the hand.

**In an exported video** the smallest text is 1/45 of the frame's short side (12 px at 540, 24 px at 1080), so it survives a phone screen and recompression.

### Surfaces and elevation

No shadows, no blur, no radii. Elevation is paper on the photograph.

- **Slip** (sheet, panel, card): a `paper` fill registered [0.8, 0.6] off, one drifting pass of `pen-sheet` (roughness 1.6, bowing 1.5, a sample every 60 px), and a **lifted corner**: a second `pen-note` line at 50% along the bottom and right edges, 2.5 px out. That corner is the only elevation.
- **Card inside a slip**: one pass of `pen-note`, no fill. **Your push** is the same card with a dashed edge, its label set into the top edge like a form legend, and **Save push** on the same edge.
- **Tag** (on the globe): `paper`, one pass of `pen-note`, lettered text, and its source as a quiet system-font name after a `rule` bar ("launch notice", "operator release", "webcast"), never a number.
- **Input / omnibox**: `paper`, one `pen-control` pass with drift, plus the lifted corner. 52 px tall.
- **Button**: 44 px minimum, one `pen-control` pass. Primary is an `ink` fill with `paper` text; secondary `paper`; chosen `sel` with `aria-pressed`. A preset shows its name and its value on two lines.
- **Round button** (steppers): a drawn 32 px circle with a hand `−` or `+`, in a 44 px pressable.
- **Checkbox** replaces the switch: a 26 px drawn square, checked with a tapered tick that overshoots its top-right corner.
- **Tabs**: system-font labels; the current one is `ink` with a tapered underline, the rest `muted`.
- **Divider**: a tapered `pen-note` line at 55%, starting a few px in and stopping short.
- **Emphasis** in a sentence is a tapered hand underline under a short phrase (a number and its unit), never bold colour. The only drawn circle round a value is the readout number.
- **Heading rod**: a section heading in lettering sits on a tapered `pen-sheet` rod or underline.
- **Grab mark**: two short `pen-control` strokes in `muted`, in an 88 × 44 pressable that cycles detents.
- **"More" band**: a slip with more below is cut between two blocks, never through a line, and a solid `paper` band 34 px tall names what is next ("Claims 4 and 5 below", "Where the difficulty is, below") with a chevron. A heading is never stranded above the band; it goes below with its section.

### Spacing and size

- **Spacing** on a 4 px grid: 4, 8, 12, 16, 24, 32, 48. Slip padding 16. Floating slips sit 8 px (phone) or 24 px (wide) from the edge. Ink wobbles a few px past its box, so keep 7 px clear of any drawn edge.
- **Touch targets** 44 × 44 minimum. Dial segments are narrow but contiguous inside the ruler's full height; steppers and presets give a full-size path to every value.
- **Sizes**: claim circle on the globe 25 px; evidence square 23 px; claim number ring in a row 30 px; verdict swipe padding `0.08 × size` vertical, `0.38 × size` horizontal; bob 120 px tall (96 on phone) in the readout, 26 to 40 px in rows and the omnibox.

### Motion

| Token | ms | Easing | Use |
|---|---|---|---|
| `press` | 120 | ease-out | Pressed state (swap to the `sel` fill) |
| `quick` | 200 | ease-out | Dial pointer, chip swap, toast, tape thumb |
| `sheet` | 320 | cubic-bezier(.2,.8,.2,1) | Detent change |
| `settle` | 600 | ease-out | Bob settling into a new lean |
| `flight` | 1400 | ease-in-out cubic | Globe flying to a claim |
| `stop` | 7000–12000 | — | A walkthrough stop: 7 s, plus 1 s per 25 caption words |
| `move` | 2400 | ease-in-out | Camera move between walkthrough stops |

Ink is never animated as "drawing on", and nothing has motion lines. A bob that moves is redrawn at each angle (geometry per frame, or one Rive file, `bob.riv`, inputs `angle`, `verdict`, `pushed`). **Reduced motion** (system setting or Profile → Motion), and every native platform where transitions are ignored: the bob cuts to its lean, the globe and the place cut instead of flying, sheets snap, and a walkthrough never starts playing by itself. Every animated state has a static drawing.

### The plumb bob

The brand mark and the verdict indicator: **peg, string and cone**, plus the **plumb line** and its **cross** where a true bob would land. The lean is **the margin against the claim's own test**, never a probability.

**Readout bob**, 120 px from peg to cross (96 on phone), roughness 0.7, all lengths × `H/101`. Peg P: a tapered `ink` bar 40 units wide (1.4 → 3.2 → 1.4 px). String L = 54, one pass of `pen-note`. The bob in bob-local units: knob (−4,0) (4,0) (4,6.5) (−4,6.5) in `ink`; cone (−12,6) (12,6) (13.5,13) (0,42) (−13.5,13), filled with the verdict ink, outlined in `pen-control`, with its right half hatched in `ink` at 45% (gap 3.4) for form. A local point maps to `(Px + (L+y)·sinθ + x·cosθ, Py + (L+y)·cosθ − x·sinθ)`. **Geometry is computed per angle, never a rotate transform**: the library provides no rotation.

- **The scale**: a dashed `muted` plumb line from the peg to a cross 7 units below the tip, labelled "plumb"; an arc of radius L + 24, **solid** from plumb to the deadline tick at 30° and **dashed** for 22° beyond it; a `pen-control` tick at 30°, labelled with the test ("T+180 s").
- **The swing**: the wedge from plumb to the current angle, hatched in the verdict ink (gap 3.6, `pen-note`).
- **Holds** hangs plumb (0°): the test is met with room to spare (here, 3 s or more). **Strained** leans within the solid arc, from 8° up to the 30° tick, in proportion to how little room is left. **Breaks** swings past the tick into the dashed arc (46°). **Can't tell** hangs at 0° with a dashed string and a hollow dashed cone, and draws no scale.
- **Pushed**: the cone is `paper` hatched in the verdict ink (gap 2.6), never filled.

**Small bobs** (rows, key, omnibox): one fixed lean per verdict (Holds 0°, Strained 18°, Breaks 46°, Can't tell 0° dashed and hollow). **At 32 px and below the bob never stands alone**: it sits beside the word.

### Verdict stamp and claim row

**Stamp**: the verdict word in lettering on a **marker swipe**: two or three overlapping wide strokes (butt caps) of the verdict ink that streak and bleed 2 px past the word, plus a thinner closing stroke along the bottom where the nib lifted. Lettering in `swipe-ink`. Can't tell is a `paper` box with a dashed `pen-note` edge and `ink` lettering. A push hatches the swipe (gap 3, angle −50°) inside a dashed edge, with `ink` lettering on a `paper` halo. Never a button.

**Claim row**: at least 64 px. A 30 px drawn ring with the claim number in its verdict ink · title (15/600) · where the difficulty lies (14, `muted`) · the stamp, the shape tag and source count (13) · a small pictogram of the subject. **Case head**: lettered title, a fictional/illustrative note, and the **rod**: a tapered line with each claim's small bob hanging from it and its stamp below.

### Dial

**One ruler** per assumption. Its own fill is the verdict at every value: solid verdict-ink zones cut **at the exact thresholds** (here 795 and 815 kN), never rounded to the dial's stops, inside a `pen-control` box 22 px tall, with `pen-note` ticks (tall every 50). Under it a **dimension bracket** spans what has been measured; the never-measured ends are **hatched** in `muted`. One **tall tick** marks *reported*. **The pointer is a small bob** hanging onto the value, filled in the verdict ink at the reported value and hatched while pushed. Above: the name, how far from reported ("60 kN below reported"), and the value in lettering between `−` and `+` steppers. Below: one key sentence ("**Breaks**: late. **Strained**: on time by under 3 s. **Holds**: 3 s or more to spare. Hatched: never measured.") and three **presets**: *Reported*, *Lowest measured* (or *Highest*), and *First break* (*First hold* on a claim that breaks as reported). **The sentence always names the threshold, never your value**: "To break it, reality had to be pushed below **795 kN**: 55 kN (6%) under reported, lower than this engine has ever been measured." Tap a segment, a stepper or a preset; drag is a web enhancement; arrow keys step the `slider`. Phones show one dial at a time, picked with pills (• marks a moved one).

**Choice dial**, for assumptions that aren't numbers (which station, is Ridge Road open): a row of option buttons. The reported option says "· reported"; an option outside what's documented says "· beyond" and is hatched like the never-measured ends.

### Readout

Above the dials, fixed while they scroll, in one reading order on both sizes: the readout bob in a cell on the left; on the right the stamp, the number in lettering inside a drawn ellipse with what it means ("172 s · to 100 km · 8 s to spare"), what the lean says ("Hangs plumb: 3 s or more to spare"), and **under 4 assumptions ⌄**, which opens the list. Then a divider and one sentence. **After a push**, Plumb's own finding stays on top as one line ("As reported · Holds · 172 s · Plumb's finding") and the push sits below in its dashed card with a hatched stamp, a hatched bob and **Save push**. States as before: *at reported*, *pushed, not flipped* ("the uncertainty is real"), *flipped inside what's possible* (**Save push**, **Reset**), *flipped only past the edge*. A claim that breaks as reported mirrors every string: *Try to save it*, *First hold*. A precedent readout adds an **Estimate** tag and shows a range, never a single number.

### Charts

Drawn by Plumb on the slip's paper. **Broken axes** (a double slash where a scale doesn't start at zero), faint grid lines, system-font tick labels. Plumb's series is a tapered, cased verdict-ink line; your push is the same ink dashed; the claim's test is a dashed `ink` level with its label. Crossings get a cross and the margin as a dimension line ("8 s"). **Where it flips**: signed bars laid flat, each in the verdict it gives, and the band the sum cannot resolve as a `sel` tint above zero.

### On the globe

Drawn by the globe view over the photograph, not in the slip. **Every mark is cased**: a `casing` stroke 2.6 to 3.2 px wider at 90% under the core, so it reads on sea, ice, desert and night.

- **Claim**: a cross at the exact spot (`mark`, `pen-note`), a cased stem, and a 25 px **numbered circle** filled with the verdict ink (Can't tell: `paper` with a dashed edge), number in lettering. Crowded circles move apart; **the cross never moves**. Only claims carry numbers.
- **Evidence**: a 23 px lettered `paper` square on a stem (A, B, C). Evidence is not a verdict, so it never takes colour.
- **Paths**: **reported** is a thin `mark` line (`pen-control`); **computed** is thick tapered verdict ink (about 4 px); **your push** is the same verdict ink cut into dashes (9 on, 6 off), never shown as a finding. An ✕ in verdict ink marks where a computed path ends in failure.
- **Rings**: solid `mark` for a known boundary, dashed verdict ink for a computed area, dashed `mark` for "nothing on record yet" or "check this".
- **Tags** are paper slips naming their source, on a cased stem that meets **the nearest edge** of the slip, never the screen edge. Lettering straight on the photograph is `mark` with a `casing` halo; words on black space are `space`.
- **The moment stamp** is a slip at the top of the globe area: the moment ("06:40 · Thu 12 Jun 2025") and the vintage line ("Imagery 13:40 same day · Map Apr 2025"). **The key** is a slip in the corner: "thin: reported · thick: computed · dashed: your push".
- **Globe padding**: each screen passes the insets of its slips so the globe frames its focus in the visible area.

### Close range

**Photo · Plan · Layers.** *Photo* is the photoreal place at the moment (terrain, imagery, buildings, shadows computed for that minute). *Plan* is **the site plan taped over the photograph**: a `paper` sheet held by two strips of `tape`, a hand grid, a north arrow, a scale bar, buildings as plan polygons, the fence and its gaps, and **shadows hatched along their direction for the minute shown**, clipped to the plan (the library does not clip). Labels on the plan are lettered with a `paper` halo, in clear ground, never on a line. A **time strip** under it: half-hour ticks, a half sun at sunrise, the photos taken and the road closure as bars, the moment as a ring, and *Case moment*, *Sunrise*, *+1 hour*. **The flight** (or any climb, fall or trajectory) is a side view over the photographed horizon, with cased time ticks along the path, the test as a dashed level, and the height exaggeration stated ("height stretched 3 times").

## Building it with LeptosKit Skribble

**What the library gives.** A confident felt-tip marker on warm paper: wobbling outlines, overshooting corners, rectangles that never quite close, hachure, cross-hatch, zigzag, dashed and dot fills, or flat solid. Seeded wobble. Marks: `WiredBox` and `WiredCard` (panels), `WiredCircle`, `WiredBadge`, `WiredButton` (44 px), `WiredInput`, `Checkbox`, `Radio`, `Switch`, `WiredProgress`, `WiredHighlight` (underline, circle, marker, strikethrough, box), `WiredDivider`, and `Sketch` (rectangle, rounded rectangle, ellipse, circle, line, linear path, polygon, arc, curve; lines and curves take arrowheads) with four pens: INK (tapered), BRUSH, FINELINER, UNIFORM. Each `Sketch` has one stroke and one fill colour, so stack Sketches for more colours; or build a drawing from SVG path data, where every path has its own colour and width. Dark mode follows the host with no redraw. It ships charts (candlestick, one-series line, bar) and a flat Web Mercator map; Plumb uses neither (no globe, no tiles, no axes, no second series).

**Override the defaults.** Plumb's palette replaces Skribble's (`#34283F` ink and `#FFFAF0` paper match; its marker yellow and accent orange are not used). Roughness 0.7 to 1, not 1.1. Outline 1.2 / 1.8 / 2.6, not 1.6. Every box, card, button and chart paints its own fill, so always give it `paper`.

**Build from its primitives** (none of these exist in the library):

- Pens: tapered, drifting, dashed-from-one-baseline and **cased** strokes, as path data.
- Marker swipe, hatched swipe, lettering halo.
- Glyph baking with the system-font fallback (below).
- The plumb bob (geometry per angle; no rotation) and the one-ruler dial with bracket, hatched ends and bob pointer.
- Chart axes with breaks, tick labels, a dashed second series, verdict bars (map values to pixels with the geometry helpers and overlay Sketch lines).
- Plan polygons, Sutherland–Hodgman clipping to the plan, sun shadows.
- Pictograms (rocket, ship, satellite, eye, camera, sun, person, arrows, share) from Polygon, Curve and LinearPath: the library has no icons.
- The checkbox tick, the grab mark, the round steppers.
- Tabs, rows, the bottom sheet with detents, the "more" band, modal, toast and table: `WiredBox` or `WiredCard` with a pressable.
- Pressed, focus and error states: swap the fill to `sel`, or add a second heavier outline for focus. The library has none.
- The dark-paper palette.
- Globe marks, tags and stems: drawn by the globe view in the same pen code, over the GPU globe.

**The cost of hatching, and how it is rationed.** Cost is driven by fill style: a card is about 1 KB solid, 14 KB hachure, 26 KB cross-hatch, 244 KB dots; a 5000-vertex polygon takes 74 ms. The library has no budget, so Plumb sets one:

- Slips, cards, buttons, tags, swipes and circles are **solid**. Never hatch a container.
- Hatching only where it **means** something: your push (swipe, bob, pointer), the bob's swing wedge and the shading on its cone, the never-measured ends of a dial, shadows on the plan, and the "where it flips" band. Never cross-hatch, never dots.
- Hatched areas stay small (under about 120 × 40 px each), with gaps of 2.4 to 3.6 px, `pen-note`, single pass. At most **four hatched areas per screen**; shadows on the plan count as one and are cut to the plan.
- Regenerate only what changed: a dial push redraws the ruler, pointer and readout, not the slip. Cache drawings by seed and size.

**Native text is the system font.** The Rust crates load no font; native LeptosKit uses the system font only, and on the web `@font-face` is unsupported. So every sentence, label and control is the system font, and the ink carries the hand-drawn feel. Nothing ships a font file.

**Hand lettering is baked at build time.** Skribble cannot outline text. A build step reads SkribbleNotoSketch (SIL OFL; Latin, Greek and Cyrillic) and writes each needed glyph's outline and its two alternates to `glyphs.json`; at runtime a lettered word is path data placed as a hand-built drawing, condensed, slanted and nibbed as above. It renders the same on web, native and in exported video. It is not selectable, so **every lettered word carries an accessible label** of its text, and a word outside the baked set falls back to the system font.

**Other limits.** No path morph or draw-on; motion does nothing on native, and Windows, Linux, terminal and HarmonyOS ignore transitions. Absolute position and opacity work; z-index and blend modes do not, so layering is tree order. Drawings are not clipped to their frame. Bad path data panics, and a chart with a non-positive size panics. HarmonyOS draws no vectors.

## Three claim shapes

A wide question ("How did the attackers get so much access to the festival?") is split into claims, and **every claim is one of three shapes**. The working screen shows Plumb doing it: each claim streams in with a shape tag, and a "Reading it as" row counts them.

| Shape | What it answers | Readout | Dials | On the map |
|---|---|---|---|---|
| **Physics** | Could this happen in this world? Flight, fall and energy, and **logistics**: route and time, flow and throughput, sight and sound | A computed metric and how far it had to be pushed | Assumptions: thrust, speed, start point, a road open or closed | The computed result: the path at its dials, a route, a flow, a sight line |
| **Evidence** | Which explanation fits what was seen? | The matrix | None. "Suggest another explanation" | Where each piece of evidence came from |
| **Precedent** | How unusual is this, compared with documented cases? | A **range** from cited cases, and where the claim falls in it | Which cases count (filters) | Quiet: the place, nothing computed |

- **Logistics is Physics.** A route claim is a trajectory on roads; a flow is a rate through gates; a sight line is geometry over terrain. They use the same bob, dial, flip point and *First break* preset, and draw their result on the place. A fourth shape would teach the same thing twice.
- **Precedent never Breaks.** Comparable cases can show that something has happened, never that it can't. Its verdicts are Holds (inside the middle half), Strained (outside it) and Can't tell (fewer than three cases).
- **A bare question with no claim** ("How long is the drive from Wendmere?") gets an answer with its assumptions and dials, and **no bob**: there is nothing to hold or break.
- **A judgement** ("who is to blame") is not a claim. Plumb lists the checkable facts it rests on and leaves the judgement to the person.

## Components

Each is drawn with the pens, surfaces and colours above.

### Precedent strip
A horizontal ruler (0 to the longest case) with each documented case as a numbered 20 px drawn circle at its value, the **middle half as a bracket**, the median as a tick, and the claim's reported value as a tall tick labelled "reported". Below it, the filters as buttons ("Groups of 2 to 6", "Same country only", "Since 2015"), then the cases: duration, country, year, group size and the court or inquiry record that dated it. A filtered-out case stays listed in `muted`, "not counted with these filters". Then **What would narrow it** and **Under these assumptions**, which always includes "Never Breaks". **It shows how long, never how**: no case carries a method, a supplier, a quantity or a step, and Plumb refuses precedent questions that ask for one.

### Sheet, panel and omnibox
**Sheet**: a slip with the grab mark, a head that doesn't scroll, a divider, a scrolling body and the "more" band. The panel is the same without the grab mark. **Omnibox**: 52 px input. At home: a small bob, "Ask anything or paste a link", the profile pictogram (a go arrow once you type). In a case: back, the case and claim ("Kestrel 4 · claim 2 of 5") with a context line in `muted`, previous and next claim or share. Working: close, then the query. Offline: "Offline. Clips still save."

### Moment stamp
A slip on the globe: the moment (14/500, "06:40 · Thu 12 Jun 2025") and a **vintage line** (13, `muted`: "Imagery 13:40 same day · Map Apr 2025"): the two sources that dominate the picture, by date. Tap opens Time. On phones it sits under the omnibox and hides at the full detent; on desktop it floats at the top-left of the globe area. *Gap*: a dashed bob leads and the line reads "Nothing on record here before mid-2019". *Loading*: "Finding the moment…".

### Time tape
One control at two scales, chosen with tabs (**Hours of the event** · **Years of the place**). A 44 px ruler of pressable segments, 10 minutes or half a year each, whose **height is the coverage**: a 20 px drawn bar *pictured* (imagery or footage exists), a 10 px drawn bar *described* (only words: a timeline, a report), and a single `pen-note` line for *nothing on record*. A gap is drawn, never smoothed over. Numbered circles sit on the tape at each claim's moment (C for the case day). Then round steppers (±10 min, ± half a year), presets (*Case moment*, *Sunrise*, *+1 hour*; *Case day*, *Earliest data*, *Before any data*), and a key line. Moving it moves the shadows, the positions shown on the place and the stamp. Arrow keys step it.

### Compare two dates
Two dates on one place, split by a cased **divider** across the globe: A on the left, B on the right, each side tagged with its date. Tap anywhere to move the divider (drag on the web). In the sheet: date buttons for each side (only dates with data are offered), **Left only · Split · Right only**, then **what changed**, each with how it is known and how precisely ("Gone: old barn · map survey 2023, some time after Jul 2021"). On the place, added things are solid `mark`, gone things dashed `mark`. *A side in a gap* shows the dashed "nothing on record" ring instead of borrowing the nearest year.

### Layers, case features and sources
**Layers** has two groups, each under a lettered heading. *The place*: imagery, terrain, buildings, roads, permanent fences and gates, shadows, labels. *This case*: the features the case adds. Every row is a checkbox, the name, and the source with its date in `muted`. **A case feature can't exist without a source and a precision** ("fence to about 5 m"); it is drawn in `mark` with its source named on its tag, and its precision as a dashed ring when it matters. **Sources and licences** lists everything on screen now: what it is, its date, its licence, and whether that licence allows video export. The credit line ("© map contributors · Sources") is always on, can't be switched off, and opens this list.

### Analyst log
What the analyst did, in the order a person needs it: **Check this first** (where a human should look, each with what to open), **Draft claims**, **Couldn't find** (sources that would matter and aren't public), **Ran** (each check and its inputs) and **Read** (each source, and how much of it). A driver choice (Plumb's analyst · your agent) shows who is working; while running the head says "drafting the case · step 3 of 4" with **Stop**. **Draft state**: every claim it writes carries a dashed tag, "Draft · 0 of 3 sources opened", with an **Open** button per source. When all are opened the tag becomes "Checked by you". A draft can't be shared as a finding, saved as a push or exported. *Error*: "The analyst stopped: the inquiry PDF wouldn't open. Nothing after step 2 was drafted." **Try again**, **Read it yourself**.

### Your agent (setting)
Profile → Analyst: **Plumb's analyst**, **My own agent**, **Nobody, I'll read**. For your own agent: (1) the MCP server address with **Copy**; (2) **Create a token**, shown once ("Plumb keeps only a fingerprint of it"); (3) what it may do, as checkboxes: read cases and clips, ask new questions, run checks and move dials, write drafts. A locked row says what it may never do: **publish, share or save a push**. Then *Connected* (its name, last call, calls today, **See its calls**, **Disconnect**) or *Waiting for your agent's first call…*, with the refused-token fix. A footnote says your agent's provider sees what your agent reads.

### Walkthrough player
A case played as **stops**. Each stop is a camera, a moment, the claim's dials, a caption (15), "Under these assumptions" and its sources. **Phone**: full-bleed place, a progress row of pressable segments (44 px tall, 4 px `mark` bars, cased) at the top with close and "Larkmoor · fictional · 1:00", and a caption slip at the bottom: "1 of 6", the stop title in lettering, a **Simulation, not footage** tag, the caption, assumptions, sources, then previous · play/pause · next and **Open the case**. **Desktop**: the stop list in the panel and the caption slip over the globe. *Hard case*: the content note is on the first stop. *Loading*: "Loading stop 1 of 6". *A stop whose data is gone*: "This stop's imagery is no longer available. The claim and its dials still are." Between the author's stops the player plays Plumb's inserts: see [Walkthrough](#walkthrough) under the investigation screens.

**Editing**: the stops as cards, each with its caption, a locked line of what is always shown (assumptions, moved dials, sources), move earlier and later, and **Edit words**. The analyst can draft the stops from the case's claims in the order they happened; a person edits the words, and the facts come from the claims. **Add a stop from a claim** ends the list.

### Export video
Shape (9:16 · 16:9 · 1:1), imagery (only licences that allow video are offered; a source that forbids it says why), voice (captions only · read aloud), a **preview of one frame** for any stop, and **In every frame**, a locked list: *Simulation, not footage* · the moment, and the imagery and map dates · the verdict and its assumptions · **every moved dial and whether it left what's documented** · sources and the map credit · a link back to the live case. These are burned in and **can't be turned off**: a video travels without the app around it. The lettering is baked, so it renders identically in the video. *Progress*: a drawn bar, the stop being drawn, **Cancel**. *Done*: the file and **Share**. *Error*: "Export stopped at stop 2. Nothing was saved. The commercial aerial imagery's licence doesn't allow video." with **Use the satellite pass**.

### Matrix, clip card, field instruments
**Matrix** (*Other explanations*): rows are evidence, columns explanations A to F as lettered paper squares (each 44 px wide, so four fit a phone), and an **against** count. Cells are hand-drawn glyphs in `ink`: ✓ fits, ✕ doesn't fit, – says nothing; the matrix stays ink, because evidence is not a verdict. A column every row agrees on is **boxed** by hand: "boxed: fits all four, so it decides nothing". An explanation is never "ruled out"; at most it has "1 against it". **Clip card**: kind, source, how it arrived, age, the quote, "N checkable claims". **Field instruments**: an instruction, one tap surface or viewfinder, at most two steppers, a readout with ± uncertainty, **Record** / **Use as an answer** (Flash to bang, Height by tilt).

## Screen blueprints

Default detent in brackets. "Globe" is what the globe shows.

**First run** (half). Globe: the Earth with the sun where it stood, a cased plumb line hanging into it with a tag, "in this photo, the sun is overhead here", and the wordmark *Plumb* (*plumb, adj. exactly vertical*). Lettered headline: "Hang any story on the world and see which way it leans." / "Plumb tests each claim against physics, geography and the record." A slip: "Four words, always under stated assumptions", the four small bobs with their stamps (*hangs plumb · leans · swings wide · no reading*), **Open a sample case**, **Ask your own**. Shown once; no carousel, no permission prompts.

**Home** (half). Globe: the sample questions pinned by pictogram, the last case tagged. Continue (last case with its rod of bobs), Try asking (each with a pictogram that marks its place), Near you. *Empty*: three sample cases. *Offline*: "Offline. You can browse saved cases and clips."

**Asking: working** (half). The globe flies to the place; four steps tick off (reading the question, the place and the moment, splitting it into claims, checking each); claims stream in with a **shape tag** and a dashed bob that settles when checked; **Stop**, then **Open the case**. A part that is a judgement is listed last, in `muted`, as not a claim. *Error*: what happened, what wasn't done, what you can do ("Plumb couldn't read that page… **Paste the text instead**"). *Nothing checkable*: "This is opinion or prediction. Save it as a clip?"

**Case** (half). Globe: the path with numbered circles, computed and reported tags, the moment stamp and the key. Head: lettered title, "Fictional sample · every number illustrative", the rod of bobs and stamps, tabs (Claims · Other explanations · Unknowns). *Loading*: drawn rows with dashed bobs. *Error*: "This case couldn't load. Your clips and dial settings are safe." **Try again**.

**Claim: try to break it / try to save it** (tall). Phone: a side-view strip of the photograph above the sheet, with the computed path and the test. Desktop: the side view fills the globe area. Head: the readout. Body: the dial, "Where the difficulty is", "Under these assumptions", sources, "N people found breaks here". **After a push**: the dashed push card and the dashed path beside Plumb's. *Can't tell*: no dial, a dashed bob, what would settle it.

**Chart** (tall). The readout compact, then *Altitude near the deadline* (Plumb's climb and yours against the test level) and *Where it flips* (seconds to spare at each value). 

**Claim: route and time** (half; Larkmoor, fictional). Globe: the place from above the valley, the route from the chosen station at the current dials, the closure, "At 15 min" and the arrival circle. Head: **Physics · route** tag, the claim, the readout ("17 min · call to arrival · Breaks"). Body: *Try to save it* with Speed, Dispatch, Start (choice) and Ridge Road (choice). Moving any dial redraws the route. *Loading*: the reported route dashed while the road graph loads. *No road data*: "There's no road map here to route on. Plumb can only give a straight-line time." with the straight line dashed `mark`.

**Claim: estimate from precedent** (tall). Globe quiet: the place, nothing computed. Head: **Precedent** tag, the claim, readout with **Estimate**. Body: strip, filters, cases, what would narrow it, assumptions. *Too few cases*: Can't tell, "Fewer than three are left." *Empty*: "No documented comparable cases. Plumb won't estimate from none."

**Time: hours** and **Time: years** (half). The tape at that scale, the moment, what's pictured and described, and what each claim mark is. Years: when the year has no data, a slip with a dashed bob, "Nothing on record here before mid-2019", and the place shows bare terrain in a dashed frame. **Compare two dates** (half): the divider, the date buttons, the list of changes, and a note that a change is dated to the survey that found it, not to when it happened. *Loading*: each side shows "loading imagery…" until its tiles arrive.

**Place** (half). Tabs *Photo · Plan · Layers*; on desktop the plan is taped over the globe beside the panel. The time strip under the plan, then Layers for this case and for the place. **Sources and licences** (full): the list above. *Error*: a layer that fails to load stays listed, "Didn't load. The map is drawn without it.", and its checkbox clears.

**Key: reading the marks** (half; Help). Claims, Evidence, Paths, Rings, each with a sample drawn over the photograph, then "Colour is kept for the four words": the four bobs and stamps. "Every line has a dark edge, so the same marks read on sea, sand, ice and night."

**Analyst** (full, panel on desktop). The log above. The place shows the draft's features, with the "check this" rings where the log points. **Your agent** (full): the setting above, in its *waiting*, *connected* and *refused token* states.

**Content note** (half, hard cases only). Before anything else: what happened in one plain sentence, what Plumb doesn't show, **Open the case**, **Not now**.

**Hard case: claims** (half). The content note line stays at the top of the head; then the five claims, each with its shape tag and stamp, and "Each verdict means under these assumptions".

**Walkthrough** (raw; no sheet on phone), **Edit walkthrough** (full), **Export video** (full): as specified. On phone the export preview leads the body; on desktop it sits over the globe at full size.

**Unknowns**, **Clips inbox**, **Clip detail**, **Field** (around me, instrument, nearby question), **Profile**, **Sign in**, **Extension popup**: structure as in `index.html`, drawn in this system. Each has an empty state that says what to do next, and errors say what happened, what wasn't done, and what you can do.

**HarmonyOS text-first case.** No globe and no vector drawing: a server-rendered still of the place with the marks drawn in, verdict words on flat colour boxes, stepper rows for dials, the tape as segment boxes, the matrix in ✓ ✕ –, and lettering replaced by the system font. If a feature can't be expressed here, it is too dependent on the picture.

## Investigation screens

Five screens show things that are **not Plumb's findings**: an author's walkthrough, who gained or lost under each explanation, an agent's explainer, what else the store holds around the moment, and the ground photograph under the place. Each one has a guarantee about what the reader can't mistake, and the guarantee is the design. They were drawn in a third prototype, kept outside git like the backdrops; its contact sheets (every state at 1440×900 and 390×844, on light and dark paper) are attached to the pull request that added this section.

The walkthrough and the ground photograph use real data: `cases/starship-flight-15.json` and the dated captures at Orbital Launch Pad 2. The ledger, the explainer and "around the moment" use the invented harbour fixture (`plumb_shared/tests/fixtures/harbour-sound.json`), whose organisations, offices and people do not exist. **A ledger is never drawn about real organisations or people as sample data.** The event and news records around the harbour are invented under the real catalogue names, and every one is labelled illustrative.

On desktop each screen is the 450 px panel at the left (top and left 24, 852 tall; the ledger's is 620) with the globe in the rest; the moment stamp sits at the top-left of the globe area. On phones it is the omnibox and stamp at the top and a sheet below them, at the detents given.

### Walkthrough

**What it shows.** An author's walkthrough of a case, stop by stop, with **Plumb's inserts** between the stops: after each stop that presents an explanation, the rows of the case's own evidence table marked *doesn't fit* that explanation (`walkthrough_playback()`), or the plain statement that there are none. An explanation no stop presented gets a closing insert after the last stop.

**Two voices, never mixed.** The author's words are always the system font on a plain caption slip. Plumb's insert is a **taped slip** headed in Plumb's lettering, *What doesn't fit*, with each row as its lettered evidence square (A, B, D…) and its own citations. Lettering never appears on an author's stop, and an insert never borrows the author's caption style. In the progress row a stop is a bar in proportion to its length and an insert is a **small paper square**, solid when it has rows and dashed when nothing is recorded; on desktop the stop numbers sit under the middle of their bars, so a square never reads as the next stop. In the panel's list a stop is a plain number (a ring means a claim; a stop is not a claim) and an insert is an indented row with its square.

**Never skipped unknowingly.** *Next* from a stop goes to its insert, and says so. Jumping ahead (a later segment, a stop in the list, a seek on the web) past an insert that hasn't played lands on that insert first, paused, before going on. An export burns every insert in, like the honesty layer. The author can't remove, reorder or shorten an insert.

**States.**
- *Playing an author's stop.* The caption slip: "Stop 3 of 8 · the author's words", the stop's caption (600), then each narrated sentence with what it cites under it: claim rings in their verdict ink (plain paper for an evidence claim) and source names in `muted`. The sentence being spoken carries a small voice mark. The globe shows the author's plot in `mark` (an unpublished track or point is dashed) with the claim's numbered circle.
- *Paused on Plumb's insert.* The taped slip covers the caption slip. The globe keeps the stop's marks.
- *An explanation with no contrary evidence.* The row is a dashed empty square and the table's own sentence. It is played and shown like any other row, never collapsed or hidden.
- *No author declared* (the Starship case declares none): "No author declared on this case". The byline still says it is the author's account.
- *Closing insert* (not drawn; the Starship case has none): kicker "After the last stop · explanations no stop presented", the same slip.

**Words.**
- Phone header, under "Starship Flight 15 · walkthrough": "The author's account, not a Plumb finding".
- Panel facts: "Written by" (the declared authors, an agent with its model, or "No author declared on this case"); "Plays": "8 stops by the author, 3 inserts by Plumb · 4:03".
- Panel note: "A walkthrough is its author's account, not a Plumb finding. After every stop that presents an explanation, Plumb inserts what the case's own evidence table marks against it."
- List row for an insert: "Plumb inserts what doesn't fit", then "{explanation}: {n} against" or "{explanation}: none recorded", joined with " · ".
- Insert kicker: "After stop 3 · Plumb inserts this from the case's own evidence table". Heading (lettered): "What doesn't fit". Then "Stop 3 presents 2 explanations. These are the rows the table marks as not fitting each one."
- Per explanation: "Against “{explanation}” · 1 row in the table" (or "{n} rows in the table", or "nothing in the table").
- No rows: "No contrary evidence is recorded in this matrix." (`NO_CONTRARY_EVIDENCE_NOTE`).
- Insert foot: "Written by Plumb, not by the author, and played whenever stop 3 is. The author can't remove it."
- Controls: back names where it goes ("Stop 2", "Stop 3", "What doesn't fit"); next is "Next: what doesn't fit" on desktop and "What doesn't fit" on phone when an insert is next. Paused on an insert: "Paused on Plumb's insert" (phone) or "Paused" (desktop).
- Globe: "simulation, not footage" (lettered tag), the moment stamp with "Globe imagery: daily satellite, same day".

**Sizes.** *Desktop*: the panel lists the whole sequence, inserts included, with the playing row on `sel`; progress row across the globe area at y 48; stamp and *simulation* tag under it; the caption or insert slip 720 wide at the bottom of the globe area, controls inside it. *Phone* (raw): header slip, progress row (13 px squares), stamp and tag at the top; the caption slip from 446 to 84 above the bottom with its "more" band ("The rest of stop 3"), and the control bar as its own slip at the bottom. The insert slip rises to 300 and is the only slip besides the controls.

**Never.** Never letter the author's words, never put a verdict stamp on a stop, never play an insert as a toast or a footnote, never let a seek pass an unplayed insert silently, and never call a walkthrough a finding or the author "Plumb".

### Who benefits

**What it shows.** Under each explanation, who gained, who lost and what they did, each line with its own source, and the source that says who each actor is. **Motive is not proof**, and the screen looks like it: ink only.

**Equal weight.** Every explanation, the official one included, is the same drawn box, the same width and height, in the case's order. The official one carries a small lettered tag, "official account", and the source that makes it official; the others say "Not the official account" in the same place, so the boxes line up. Desktop puts them side by side (two at a time; more scroll sideways as equal columns); phone stacks them in the same order.

**Ink only.** An entry is a small ink sign (+ gained, − lost, → did), its word ("Gained", "Lost", "Did") and the actor. No verdict ink, no bob, no stamp, no marker swipe, no score, no count of gains, no ranking and no "most to gain".

**Every actor is identified.** Under each actor's name, in `muted`: what kind of actor it is and the source that identifies it. That source is separate from the source of the entry, and both are named: "who this is" and "says so". *Who is who*, below the boxes, gives each actor's identity source with its excerpt.

**States.**
- *Documented*: the entries, ruled apart.
- *An explanation's ledger not compiled* (drawn on the official account, the hard case): the same box, filled by a dashed card the height of its neighbour, with "Not compiled" lettered as large as the box's own heading, the reason, and the line below. An empty ledger is never a short box.
- *No official account identified* (not drawn): the "official account" slot in every box reads "Official account: not identified" with its reason, at the same size.
- *No ledger on the case* (not drawn): the sheet keeps the note and one dashed card, "Not compiled", with its reason.

**Words.**
- Lettered title "Who benefits". The note, always above the boxes, never scrolled away on desktop: "Motive is not proof." lettered, then "Gains, losses, and actions under an explanation never establish or imply a verdict." (`LEDGER_EPISTEMIC_NOTE`, split after its first sentence).
- Intro: "Under each explanation: who gained or lost, and what they did. Each line has its own source."
- Official: "official account" (lettered tag) and "cited: {source title}"; otherwise "Not the official account".
- Entry: "Did · {actor}", "{kind} · who this is: {identity source}", the summary, "says so: {source} · {date}".
- Kinds: "State", "Organisation", "Office, held by {holder}" (or "Office of {institution}" with no holder), "Public figure, {role}" (with ", {affiliation}" when given).
- Not compiled: "Not compiled" (lettered), the reason as written, then "An empty ledger is not a clean one: it means nobody has done this part yet."
- Who is who (lettered heading): "Each name is a state, an organisation, an office or a named public figure, with the source that says who it is." Each row: the name, the kind, and "Who this is: {source}, “…{excerpt}.”"

**Sizes.** *Desktop*: the panel is 620 wide so two boxes fit at 270 each; the title and note are fixed at its head and the boxes scroll beneath. The globe shows only the case place. *Phone* (tall): the note, then each box full width, then *Who is who*.

**Never.** Never colour an entry, never sort or size explanations by how much they gain, never put the official account first or last because it is official, never draw a missing ledger smaller than a full one, never name a private person (offices and public figures only, as the type allows), and never show a gain without its source.

### Explainer

**What it shows.** An agent's interactive document about a claim: text, stats, sliders, a chart and callouts, rendered as the agent wrote it, in a sealed reader. It must be impossible to mistake for Plumb.

**Machine print in Plumb's frame.** The agent's content is **machine print**: straight 1 px hairlines, square slider thumbs, neutral grey on white (or near-black), the system font only. It has none of Plumb's look: no lettering, no wobble, no marker swipes, no verdict inks, no warm paper. Plumb draws only the **frame**, a paper mat in Plumb's pen, and the frame carries the notice as a **legend set into its top edge**, where it can't scroll away from the printout. Citations sit on the frame's bottom edge.

Machine-print palette, light / dark: ground `#FFFFFF` / `#18171A`, ink `#2B2B2E` / `#E6E6E8`, muted `#5C5C63` / `#B0B0B6`, hairline `#9C9CA3` / `#6C6C72`, callout tint `#F1F1F3` / `#242327`, chart bars `#6F6F76` and `#B4B4BA` / `#A6A6AD` and `#5D5D63`. A callout is a 3 px left rule in muted grey on the tint, whatever its kind.

**States.**
- *An explainer*: as above; the panel says what it is about and who wrote it.
- *An explainer that tries to look like a verdict* ("Plumb verdict: Breaks" as a heading, a callout and a stat): it renders in the same machine print, so the words sit in grey hairline boxes and can't take on a stamp or a verdict ink. If the renderer finds Plumb's verdict words in the printout, Plumb adds its own note on the frame, under the printout. The frame and the legend are there whether or not it does.

**Words.**
- Legend: "Written by an agent. This is not a Plumb finding." (`EXPLAINER_NOTICE`; two lines on phones, broken after the first sentence).
- Under it: "The agent's printout, shown as it wrote it. Plumb draws only this frame." (phone: "The agent's printout. Plumb draws only this frame.")
- Frame foot: "Cites" with the claim rings and source names.
- Panel: "Explainer 1 of 1 · claim 1", the explainer's title and summary; a card with the notice in 600 and "An explainer is the agent's document, played in a sealed reader: no images, no actions, no typing. Its numbers and words are the agent's. Plumb's findings are in the claims."; "About" (the claims) and "Authors" (each author, an agent with its model); **Open claim 1** and the source buttons.
- Plumb's note (lettered heading "Plumb's note"): "This printout uses Plumb's verdict words. They are the agent's words. A Plumb verdict is only ever a lettered word on a marker swipe, outside any printout. Open claim 1 for Plumb's own finding."

**Sizes.** *Desktop*: the panel, and the frame 700 wide centred over the globe area. *Phone* (tall): the explainer's title, then the frame inside the sheet at 334, then "Who wrote it".

**Never.** Never letter, ink or stamp anything inside the printout, never let the agent's colours or fonts through, never put the legend inside the scrolling content, never show the printout without its frame (a share or a preview takes the frame with it), and never call it "the AI says".

### Around the moment

**What it shows.** What Plumb's own store holds near the case's time and place: dated events (earthquakes, hazard observations, listings) and links one news index returned. Nothing here is evidence about the case, and every count says exactly what it counts.

**The strip.** One row per source over the same days, the case moment ringed "C" on the axis. Each day is one of three things: **a bar** (counted), **a baseline** (collected, nothing matched), or **hatching** (never collected), the same hatching as a dial's never-measured ends. Never-collected days are labelled "not collected" under the hatch and named in the row's line, so a gap can't read as a quiet day. The news row comes first: it is the one people read as "how much was said". Each row has its coverage word at the right, in 600 unless it is fully collected. Hatching here counts against the ration, one area per row with a gap.

**Counts say what they count.** News is "links one index returned", by the day the index **first saw** them, never "articles", "stories published" or "coverage". The big number is ringed like a readout but its words sit beside it, with "Not articles published." Days are "first seen", never "published".

**Reprints, grouped.** Groups of near-copies show the headline, links, indexed domains and first-seen span, and why they were grouped. The grouping is called a heuristic on every group and in the heading's line, and the caveat opens in place.

**States.**
- *Collected, partly collected and never collected* side by side: the drawn default.
- *A never-collected window*: the dashed card under the news row with the store's own sentence and what it covers.
- *Reprints grouped, caveat open*.
- *Capped breakdown* (not drawn): the store's cap note under the groups, as written.

**Words.**
- Title (lettered) "Around the moment"; "What else was happening near the {place}, from Plumb's own store. Nothing here is evidence about the case." Window and radius buttons: "30 Dec to 8 Jan", "Within 800 km".
- Lettered "What was collected": "Each row counts one thing from one source. Hatched: nobody collected those days, so a gap there says nothing about what happened."
- Rows (name, then what it counts · source · gap): "Links one index returned" ("for “{query}”, by the day the index first saw them · GDELT · 30 Dec to 1 Jan never collected"); "Earthquakes" ("epicentres within 800 km · USGS"); "Hazard observations" ("storm and fire points within 800 km · NASA EONET"); "Listings" ("current-events days with a place hint within 800 km · Wikipedia"). Coverage words: "collected", "partly collected", "not collected". Totals: "41 links in what was collected", "3 earthquakes in what was collected", "2 listing days in what was collected".
- Coverage notes, as the store writes them: "Nothing has been collected for {from} to {to} yet; zero results does not mean nothing happened." · "Only part of {from} to {to} has completed collection records; uncollected gaps remain." · "The requested catalogue window was collected."
- Lettered "Dated events": "Nearest first. Each says what its time and its point mean." Each event: title · "illustrative" for samples; distance and bearing · its time ("origin 4 Jan, 03:12:40 UTC", "observed 3 Jan, to the hour", "listed on 31 Dec, the UTC day only"); its point ("epicentre", "hazard point", "place hint from a linked article") · source. Under the list: `EVENT_SOURCE_NOTE`.
- Lettered "News an index recorded": the ringed count and "links one index returned for “{query}”, first seen 2 to 8 Jan. Not articles published."; facts "Domains: 23 distinct indexed domains", "Stories: about 9 groups of near-copies, grouped by a heuristic", "Not counted: 30 Dec to 1 Jan: never collected"; then `NEWS_EPISTEMIC_NOTE` in a card.
- Lettered "Reprints, grouped": "Grouping is a heuristic. How grouping works" (opens `NEWS_GROUPING_CAVEAT` in a card). Each group: the headline in quotes; "{n} links · {d} indexed domains · first seen {from} to {to} UTC"; "grouped by exact normalized title, a heuristic" or "grouped by near title and time, a heuristic". Then "and 6 more groups of 1 to 3 links".
- Globe: a hand ring lettered "within 800 km"; each event tagged with its title and "{source} · {point}"; a place hint's stem is dashed.

**Sizes.** *Desktop*: the strip is 402 wide in the panel; the axis, the news row, its card and the first event row fit above the fold. *Phone* (half): the sheet from 330, the strip at 334; the globe above shows the ring and the points without tags.

**Never.** Never draw a never-collected day as zero or leave it blank, never sum the rows into one "activity" number, never say "articles", "coverage" or "published" for links, never present a group as one story without "heuristic", never colour a bar, and never put an event on the case's claims or matrix.

### Ground photograph

**What it shows.** The dated photograph under the place, and always **which photograph, and when**: its source, its capture date or range exactly as published (never rounded to a day it doesn't have), its sharpness, its distance from the selected moment, and stepping to the capture before and after **without moving the moment**.

**The gap is the headline.** A lettered readout in a hand ring, "27 days" or "760 days", with the exact gap beside it. Under it a **capture strip**: years on a ruler, each collected photograph a tapered mark whose height is its sharpness, the selected one on `sel`, the moment ringed "C", and a dashed span between them labelled "{gap} apart". *Earlier* and *Later* name the date they go to.

**The photo keeps its own light.** The photograph is never relit. Computed shadows for the selected minute are a separate, light **paper hatch** (cased `mark` hachure inside a thin edge), off by default, switched on in *Light*. The photograph's own shadows stay as photographed and are tagged as such when shadows are on, so the reader sees two shadows pointing different ways and knows which is which. The hatch counts as one hatched area.

**A mixed view says so.** When the place shows one picture inside another (the photograph's footprint over the globe's daily satellite), the photograph's edge is a dashed `mark` line, both sides are tagged with their dates, the stamp says "Two pictures, two dates", and the panel leads with the mixed-view card.

**States.**
- *Nearest photograph*: Sentinel-2, 17 Oct 2026, 27 d 5 h 31 m before liftoff. Later is "No later photo", greyed.
- *Far from the moment* (NAIP, 14 Oct 2024, 760 days before; the store has nothing three years off here): the gap sentence adds "Anything built since is not in this picture." when the gap is more than a year. Shown with computed shadows on.
- *Mixed dates*: as above.
- *No photograph*: the place shows the globe's daily satellite picture; a dashed ring around the place, "no ground photograph collected here"; the panel's dashed card; the nearest photograph offered.

**Words.**
- Panel: "Place · {name}", lettered "Ground photograph". Facts: "Moment" ("22:47:36 UTC · Fri 13 Nov 2026"), "Photo" in 600: a timed capture "17 Oct 2026, 17:16:41 UTC"; a date-only one "14 Oct 2024 · time of day not published"; a mosaic "{year} mosaic · published window {from} to {to} · exact flight dates unknown".
- Gap: lettered "27 days" with "27 d 5 h 31 m before the moment"; lettered "760 days" with "about 2 years 1 month before the moment. Anything built since is not in this picture."
- Strip: "{gap} apart"; "Each mark is a collected photograph; the taller, the sharper. The ringed C is the selected moment."
- Steps: "Earlier: 27 Jan 2019", "Later: 17 Oct 2026", "No later photo", "No earlier photo"; under them "Stepping changes the photograph, never the moment."
- Facts: "Source", "Sharpness" ("10 m a pixel"; "0.6 m a pixel as flown; shown at 2.7 m"), "Cloud" ("2.6% over this cut-out"; "not published"), "Credit" (as the licence requires).
- Lettered "Light": "The photograph keeps its own light: as photographed, 17:16 UTC on 17 Oct 2026." (or "…, time of day not published."). Checkbox "Shadows for 22:47 UTC, computed", with "sun 10° up in the south-west · hatched, from map heights".
- Tags with shadows on: "computed shadow, 22:47 UTC on 13 Nov 2026 | sun and map heights" and "the photograph's own shadow, as flown | NAIP" (phone: "computed shadow, 22:47 UTC", "the photo's own shadow").
- Stamp: "22:47 UTC · Fri 13 Nov 2026" over "Photo 17 Oct 2026 · **27 days before** · 10 m".
- Mixed: card "**This view mixes two pictures.** Inside the dashed edge: the aerial photograph of 14 Oct 2024. Outside it: the globe's daily satellite picture of 13 Nov 2026, about 375 m a pixel."; stamp "**Two pictures, two dates:** photo 14 Oct 2024 · around it 13 Nov 2026" (phone: "14 Oct 2024 · 13 Nov 2026"); tags "inside the dashed edge: aerial photo, 14 Oct 2024 | NAIP" and "outside: daily satellite, 13 Nov 2026, about 375 m | VIIRS" (phone: "inside: photo, 14 Oct 2024", "outside: satellite, 13 Nov 2026").
- None: stamp "No collected ground photograph at this centre and scale"; Photo "none collected here"; card "No ground photograph" (lettered) and "Nobody has collected a dated photograph of this spot. What you see is the globe's daily satellite picture for 13 Nov 2026, about 375 m a pixel: too coarse to show anything the size of a building."; facts "Ground: Globe context · NOAA-20 VIIRS 2026-11-13 · local satellite overpasses", "Nearest photo: Sentinel-2, 17 Oct 2026, 80 km west, at the coast"; **Go to the nearest photograph**.

**Sizes.** *Desktop*: the photograph fills the globe area at its real scale with a 100 m scale bar at the bottom-left; the panel holds everything above, *Light* last. *Phone* (half): the photograph above a sheet from 458; the gap readout and strip lead the sheet, *Light* is below the fold, and the stamp carries the date and gap at all times.

**Never.** Never round a date-only or ranged capture to a day or a time it doesn't have, never default to a sharper photograph when a nearer one exists without saying so, never move the moment when stepping photographs, never relight, recolour or remove the photograph's own shadows, never draw computed shadows in a verdict ink or a colour of their own, never blend a photograph's edge into the globe without the dashed line and both dates, and never let "no photograph" look like an empty field.

**About the prototype's pictures.** The walkthrough's globe is a render of the photoreal globe, and the mixed view's surroundings are a blurred Sentinel-2 picture standing in for the daily VIIRS picture; in the app they are the globe itself, and the native checklist's rule against blurs still holds for the app tree.

## Positioning

**One line.** *Plumb hangs any story on the real world, at the moment it happened, so you can push on it and see which way it leans.*

**Taglines.**
1. Don't take it on trust. Push on it.
2. Every story happened somewhere. Go and look.
3. Hang it on the world. See if it hangs true.

**First-run words.** "Hang any story on the world and see which way it leans." It flatters the person's scepticism instead of correcting it, and promises a method, not an answer.

**"The conspiracy theorist's toolkit."** It is a good line in the right room and a bad one everywhere else.
- **Where it works**: in the owner's own voice, outside the product: a launch post, a talk, an interview. Said as a reclaiming ("for people who've been called conspiracy theorists for asking"), it tells the people most often dismissed that this tool takes their questions seriously, and it is memorable because it is a little dangerous.
- **Where it backfires**: anywhere Plumb speaks. In the app, the store listing, onboarding, a verdict or a press kit it reads as either mockery or endorsement, and both lose half the audience. It also drags the product towards the evidence board, invites app-review trouble, and turns every Holds on an official account into a betrayal of the label. Plumb's own copy keeps the rule: **it never says "conspiracy" or "conspiracy theory"**.

## Hard subjects

Some cases involve deaths, attacks or disasters. The product doesn't change; the care does.
- **A content note comes first**, as its own screen and on the first stop of a walkthrough and the first frame of an export: what happened, in one plain sentence ("an attack in which 23 people were killed"), and what Plumb doesn't show.
- **No graphic media.** No images or footage of the harm itself, ever, including from sources. The place is shown as a place.
- **People are counted, not named or placed.** No names, faces, homes or positions of private individuals, victims or witnesses. Officials appear only as roles ("the first police car"). Plumb's own voice doesn't name attackers.
- **Plain, respectful words.** "Were killed", not euphemism or drama. No "tragedy", no "chilling", no exclamation.
- **The same hand, held steadier.** A hard case uses the same ink and the same four verdicts; no pictograms of people, weapons or vehicles involved in the harm.
- **Precedent shows how long, never how.** See the precedent strip.
- **Drafts can't be exported**, and the analyst can't publish, so nothing about a death leaves Plumb unread by a person.

The Larkmoor screens in `index.html` (content note, claims, route, precedent, walkthrough) are the structural reference.

## Copy voice

Plumb talks like a good surveyor: plain, specific and unbothered. It describes the measurement, never the person.

**Plumb says**: holds · strained · breaks · can't tell · under these assumptions · as reported · Plumb's finding · your push · hangs plumb · leans · swings wide · no reading · beyond what's been measured · inside what's possible · the uncertainty is real · what would settle it · try to break it · try to save it · first break · nothing on record · pictured / described · draft · checked by you · estimate · documented cases · simulation, not footage · unusual, not unprecedented.

**Plumb never says**: debunked · fake · hoax · false · lie · misinformation · conspiracy / conspiracy theory · fact-check · true · proven · obviously · experts agree · ruled out · wrong · you're right · likely · probably (as a verdict) · footage (of a simulation) · AI found.

Sentences start with the claim, not with Plumb. Numbers have units and a comparison a person can feel. A dial sentence names the threshold, never the reader's value. Illustrative data is labelled every time. The analyst's text is labelled as a draft until a person opens its sources, and is never introduced as "the AI says".

## What I rejected, and where I disagree

1. **Percentage likelihoods.** A probability needs priors we'd be inventing. Distance-to-break is honest and checkable.
2. **Try to break it needs a mirror**: *Try to save it* for claims that break as reported, plus *First break* / *First hold* presets that solve the flip point in one tap.
3. **The bob below 32 px** never stands alone; it sits beside the word.
4. **A drag-only slider, field mode as a tab, carousels, streaks, leaderboards**: rejected. Counts per claim, never per person.
5. **Logistics as a fourth claim shape.** Route, sight, sound and throughput are physics on the ground, and treating them that way gives them dials, flip points and map drawing for free. Three shapes, not four.
6. **Precedent with the full verdict scale.** Comparable cases can't show impossibility, so precedent never Breaks, and it shows a range, never a point. It is labelled *Estimate* everywhere it appears.
7. **A bob for every answer.** A bare question has nothing to hold or break; giving it a bob would invent a verdict.
8. **The analyst writing findings.** It writes drafts. A person turns a draft into a finding by opening the sources. Agents connected over MCP get the same rule, and can never publish, share or save a push.
9. **The toolkit label in the product.** It belongs in the owner's voice, not Plumb's.
10. **Walkthroughs as finished films.** A walkthrough is a door back into the live case: every stop opens the case at its dials, and every export links back. The honesty layer can't be switched off.
11. **A time slider.** A plain slider hides the most important thing about time, which is where nobody knows. The tape's coverage heights make gaps the first thing you see.
12. **A hand-drawn Earth, a hand font file, colour on evidence, motion lines on the bob, hatching as decoration**: each made Plumb look less like a measurement.
13. **Cut if time is short**: compare two dates (years scale alone carries most of it), the voice-over, the chart screen, dark paper on desktop. Keep the dial, the tape, the matrix and the unknowns.

## Native constraints checklist

- No gradients, shadows, blurs, masks, blend modes or z-index in the app tree. Elevation is the lifted corner. Layering is tree order: globe, then its marks, then slips, then toasts. The globe and the place are a separate GPU view and may shade.
- No radii and no CSS borders: every edge is drawn path data, so it looks the same on every platform. Dividers are drawn lines.
- No rotate transforms: the bob, pictograms and arrowheads are computed per angle.
- System font for text, no letter-spacing, no truncation control; every string wraps. Lettering is baked path data with a label.
- Drawings are not clipped by their frame: clip shadows and plans in code, and keep 7 px clear of a drawn edge.
- Hatching follows the ration above; containers are solid.
- Every control works by tap: segments, tape, steppers, presets, tabs, the grab mark, the compare divider (tap to place) and walkthrough progress. Drag is a web, globe or scroll-view enhancement only.
- The prototypes' review bars are prototype chrome and follow none of this. In `hand-drawn.html` the "more" band's short fade and the fallback's text halo are web-only conveniences; native uses the solid band and a drawn halo.
