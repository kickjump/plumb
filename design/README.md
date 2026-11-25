# Plumb design direction

Open [`prototype/index.html`](prototype/index.html) in any browser. It is one file with no network requests. The bar at the top jumps between the 40 screens and states, switches between 390×844 and 1440×900, and toggles night, reduced motion and the sun. `[` and `]` step through the screens. Every number in it is **illustrative sample data**. The hard case, the logistics claim, the precedent cases and the walkthrough use **Larkmoor**, a fictional festival in a fictional valley; its people, places, sources and court records do not exist.

## The idea

Plumb is a surveyor's instrument for stories. A plumb bob is how builders have checked "is this true?" for four thousand years: hang a weight on a line and see whether the wall agrees with gravity. Plumb hangs a reported event on the real world, at the moment it happened, and lets gravity, distance, time and evidence pull on it. It never says *false*. It says *this hangs true*, *this leans*, or *this falls*, gives the reason, and hands you the dials. You either learn why it holds, or you find where the real uncertainty is.

### Principles

1. **The world is the page.** A photoreal globe is always there, and every claim has a place on it. Close in, it becomes the place itself, in 3D. Panels float over it and never replace it.
2. **Every case has a moment.** A place without a time is half a fact. The moment and the age of everything drawn are always on screen, and a gap in the record is drawn as a gap.
3. **Hand over the dials, not the verdict.** Every finding comes with the assumptions it rests on, as controls you can push. A verdict only means something if you could have moved it.
4. **Measure distance, not belief.** Plumb reports how far reality had to be pushed, never a percentage chance of truth.
5. **What we don't know is content.** Unknowns, gaps and the evidence that would settle a question are shown as prominently as the findings.

### How it fits together

A **case** is a place, a moment and a few claims. Everything new hangs on those three. **Time** is the moment, made into a control. The **living map** is the place, seen up close at that moment, with every layer sourced. **Wider questions** become claims of one of three shapes, so they get the same verdicts and dials. The **analyst** (Plumb's or your own agent) drafts a case, and a person turns a draft into a finding by opening its sources. A **walkthrough** is a case played back stop by stop, and an exported video carries the case's honesty with it. A **hard subject** is the same product with more care in the words. There is still one omnibox, one globe, one sheet and four verdicts.

## Three directions considered

**A. Surveyor's atlas over a photoreal Earth (chosen).** Paper-and-ink instrument panels over a globe as realistic as we can make it: black space, a sunlit Earth at its real sun position, city lights on the night side, a thin atmosphere, real imagery up close. Ink type, and one survey-tape orange reserved for "breaks". It reads as a field notebook laid over a satellite photograph: calm, careful, physical, the tone a sceptical reader trusts. **The photoreal globe is a requirement of the product, not of this direction.**

**B. Mission control.** Dark telemetry panels over a dark globe. Rejected: it is the dark UI everyone ships, it frames every case as spectacle, "Breaks" becomes an alarm, dark panels melt into dark imagery, and it leans on glows native can't draw.

**C. Evidence board.** Dossiers, cork, red string. Rejected: it is the visual language of conspiracy content. It would tell the audience Plumb most wants to reach that it is playing their game, and everyone else that it is mocking them.

Night is a second palette of A, not a direction. Paper is the default.

## Information architecture

```
Globe (always) ── moment stamp (on any case) ──► Time: hours · years · compare two dates
├── Omnibox ── ask, paste, or a wide question ──► Working (sorts it into claims) ──► Case
│                                     ├── Claims ──► Claim: Physics · Evidence · Precedent
│                                     ├── Other explanations (matrix) · Unknowns
│                                     ├── Place (close-range 3D) ──► Layers ──► Sources and licences
│                                     ├── Analyst log (drafts) · Walkthrough ──► Edit · Export video
│                                     └── Content note (hard cases, before anything else)
├── Sheet: Continue · Try asking · Near you · Clips
├── Locate ──► Around me (field mode): instruments · asked near you
├── Clips ──► Clip ──► Case
└── Avatar ──► Profile · Sign in · Settings (Appearance · Motion · Analyst: Plumb's, your agent, or none)
```

**Phone.** No tab bar: a search field at the top, a sheet at the bottom, a locate button. Field mode is the globe zoomed to you; the place view is the globe zoomed to a case. Back always goes up one level of the tree, never through history. Detents: `peek` (196 px), `half` (54%), `tall` (64%, claims) and `full`, changed by tapping the handle.

**Desktop and web at 760 px and wider.** The sheet becomes a 440 px panel docked left, inset 16, with the omnibox inside its top; the matrix widens it to 620. The globe frames its focus in the uncovered area. Map controls float bottom-right. `Enter` submits, arrows nudge a focused dial or tape, `Esc` goes back.

**Extension** (a 360 px popup) and **share sheet**: the page, the claims found on it, a collection picker, **Clip**. No case work happens there. **HarmonyOS**: the same tree, text-first.

## Visual system

All values are copy-ready. Contrast is WCAG 2.x against the surface the token sits on. Define tokens as Tailwind theme colours (`bg-paper`, `text-holds`).

### Colour: paper (light, default)

| Token | Hex | Role | Contrast | Class |
|---|---|---|---|---|
| `paper` | `#ECE8DE` | Ground where there is no globe (HarmonyOS, extension, loading) | — | `bg-paper` |
| `surface` | `#FBFAF6` | Sheets, panels, cards, omnibox, moment stamp | — | `bg-surface` |
| `surface-2` | `#F2EEE5` | Insets, skeletons, pressed rows, source badges | — | `bg-surface-2` |
| `line` | `#CFC8B8` | Dividers and resting borders (decorative) | 1.6 on surface | `border-line` |
| `edge` | `#8A8374` | Control outlines, tags | 3.6 on surface | `border-edge` |
| `rim` | `#8A8374` | Border of a surface floating over the globe | 3.6 on surface, 3.2 on snow | `border-rim` |
| `ink` | `#1B1A17` | Primary text, primary button, dial thumb | 16.7 on surface | `text-ink` |
| `ink-2` | `#57534A` | Secondary text, bob line, reported tick | 7.3 on surface | `text-ink-2` |
| `ink-3` | `#6B665C` | Tertiary text, metadata, true mark, rows set aside | 5.5 on surface, 4.9 on surface-2 | `text-ink-3` |
| `holds` / `-wash` | `#1D5A77` / `#DDE9EF` | Verdict Holds, "fits" | 7.2 on surface, 6.1 on wash | `text-holds` |
| `strained` / `-wash` | `#7D5200` / `#F4E5C6` | Verdict Strained | 6.5, 5.5 | `text-strained` |
| `breaks` / `-wash` | `#AE3410` / `#F7DED4` | Verdict Breaks, "doesn't fit" | 6.1, 5.0 | `text-breaks` |
| `unknown` / `-wash` | `#5A574F` / `#E7E4DD` | Verdict Can't tell | 6.9, 5.7 | `text-unknown` |
| `zone-possible` | `#E2DCCD` | Dial: possible zone | thumb 12.7 | `bg-zone-possible` |
| `zone-beyond` | `#F1CDBF` | Dial: beyond possible or documented | thumb 11.8 | `bg-zone-beyond` |
| `on-ink` | `#FBFAF6` | Text on ink buttons | 16.7 | `text-on-ink` |
| `on-globe` | `#F4F1E8` | Status bar, home bar and walkthrough progress over the globe | 18.6 on space | `text-on-globe` |

### Colour: night

| Token | Hex | Contrast | | Token | Hex | Contrast |
|---|---|---|---|---|---|---|
| `paper` | `#101213` | — | | `holds` / `-wash` | `#86BDD9` / `#1F3440` | 8.4, 6.3 |
| `surface` | `#1A1C1E` | — | | `strained` / `-wash` | `#E3B35C` / `#3A2E17` | 8.9, 6.9 |
| `surface-2` | `#24272A` | — | | `breaks` / `-wash` | `#F28F69` / `#40241A` | 7.3, 6.0 |
| `line` / `edge` | `#3A3E41` / `#7C8186` | 1.6, 4.4 | | `unknown` / `-wash` | `#ADA99F` / `#2E2F30` | 7.3, 5.7 |
| `ink` / `ink-2` / `ink-3` | `#EEEAE0` / `#B5B0A5` / `#9C978C` | 14.2, 7.9, 5.9 | | `zone-possible` / `-beyond` | `#34383B` / `#4A2A1F` | thumb 9.9, 10.7 |
| `rim` | `#6E7479` | 3.6 on surface, 4.4 on space | | | | |

**Rules.** Verdict colours are for verdicts and fits or doesn't fit; nothing else is orange. A verdict always shows a word and a bob shape, so colour never carries meaning alone. The dial zones are 1.1:1 apart, so they also differ in shape (possible 20 px, beyond 10 px). **No new colours were needed for time, the place, the analyst or walkthroughs**: coverage is shape, drafts are a tag, and the export frame reuses the overlay tokens. Rows set aside (a precedent case filtered out, evidence that doesn't separate explanations) change to `ink-3` and say why; they never fade by opacity, which took them below 4.5:1.

### Default theme: paper

I put both palettes over the globe at both sizes and chose **paper**. A night panel on a dark globe is the mission-control look and dissolves into it (1.2:1 against space); a paper panel is 20:1. Ink on paper over a photograph is the identity, and long claims, dials and the matrix read better dark on light, outdoors in daylight. The cost is glare after dark: night is one tap (Profile → Appearance), and field mode offers it after sunset. We don't follow the system setting by default.

### The globe layer

**The Earth** is drawn by the GPU globe and is not a token: black space, a sunlit sphere at the real sun position, a soft terminator, city lights, ocean glint, relief, a thin limb, real imagery up close. The prototype draws a procedural stand-in outside `#app`, where shading is allowed.

**The place** is the same view, zoomed to a case: a terrain mesh with imagery draped on it, buildings extruded from map footprints (height from tags, else by type), trees, roads, permanent fences and gates, and the case's own features. **Shadows are computed for the chosen minute** from the sun's position at that place, and after sunset the scene dims. The prototype's stand-in is a perspective canvas renderer with hillshade, gable roofs and projected shadows; the real build uses the globe's 3D tiles.

**Overlay colours** are theme-independent. Everything the globe layer draws is *lit on dark*: a bright core in a near-black casing, as cartographers case roads.

| Token | Hex | Role | On casing / night ocean |
|---|---|---|---|
| `holds-lit` | `#86BDD9` | Holds | 9.8 / 9.7 |
| `strained-lit` | `#E3B35C` | Strained | 10.4 / 10.2 |
| `breaks-lit` | `#F28F69` | Breaks | 8.5 / 8.4 |
| `unknown-lit` | `#D2CEC3` | Can't tell, gaps, closures, "check this": always dashed | 12.8 / 12.5 |
| `reported-lit` | `#F4F1E8` | Reported paths, known boundaries, case features, "you", things added | 17.8 / 17.4 |
| `context-lit` | `#C9CDD0` | Context paths and things gone, dashed | 12.5 / 12.3 |
| `casing` | `#06080A` | Casing, outer ring of a pin | 17.1 on snow, 8.4 on desert |
| `slate` | `#101315` | Label fill, pin centre, moment stamp in night | 15.5 for `#EEEAE0` |

Worst case: over dusk asphalt (`#5F646C`) a cased line is 3.4:1, at the non-text floor. Pins carry a number, so colour never works alone. The *globe overlays on any imagery* screen draws everything over eight grounds with live ratios.

### Type

The system font only, no letter-spacing. Hierarchy from size, weight and three inks; tabular figures in readouts on the web.

| Step | Size / line | Weight | Use |
|---|---|---|---|
| `xs` | 12 / 16 | 400–600 | Metadata, legends, tags, vintage line |
| `sm` | 14 / 20 | 400–700 | Body, rows, readout sentences |
| `base` | 16 / 24 | 600 | Claim titles, inputs, buttons, walkthrough captions |
| `lg` | 18 / 24 | 700 | Dial values, section titles |
| `xl` | 20 / 28 | 700 | Case title |
| `2xl` | 24 / 32 | 700 | Readout metric, first-run headline |
| `4xl` | 36 / 40 | 700 | Instrument readouts |

Never below 12 px in the app. **In an exported video the smallest text is 1/45 of the frame's short side** (12 px at 540, 24 px at 1080), so it survives a phone screen and recompression.

### Spacing, size, radius

- **Spacing** on a 4 px grid: 4, 8, 12, 16, 24, 32, 48. Sheet gutter 16. Floating surfaces sit 8 px (phone) or 16 px (wide) from the edge.
- **Touch targets** 44 × 44 minimum. Pills are 36 px inside a 44 px pressable. Tape and dial segments are narrow but contiguous inside a 44 px track, and steppers and presets give a full-size path to every value.
- **Radius**, one per box: 3 (track segments), 6 (source badges), 8 (tags), 12 (buttons, insets), 16 (cards, omnibox, stamp), 24 (sheet), full (pills, chips, marks).
- **New sizes**: tag 24 px tall; source badge 20 × 20 (`surface-2`, 1 px `line`, `xs`/700); claim mark on a tape 20 px circle; coverage segments 20 / 10 / 2 px.
- **Elevation** without shadows: a floating surface is `surface` with a 1 px `rim` border. Stacking is tree order.

### Motion

| Token | ms | Easing | Use |
|---|---|---|---|
| `press` | 120 | ease-out | Pressed state |
| `quick` | 200 | ease-out | Dial thumb, chip swap, toast, tape thumb |
| `sheet` | 320 | cubic-bezier(.2,.8,.2,1) | Sheet detent change |
| `settle` | 600 | ease-out | Bob settling into a new lean (Rive) |
| `swing` | 1600 / 3200 | ease-in-out, loop | Breaks / Can't tell swing (Rive) |
| `flight` | 1400 | ease-in-out cubic | Globe flying to a claim |
| `stop` | 7000–12000 | — | How long a walkthrough holds a stop: 7 s, plus 1 s per 25 caption words (the prototype holds 7 s) |
| `move` | 2400 | ease-in-out | Camera move between walkthrough stops |

**Reduced motion** (system setting or Profile → Motion): no swing (the arc shows the range), the globe and the place cut instead of flying, sheets snap, walkthrough stops cut, and a walkthrough never starts playing by itself. Every animated state has a static drawing. The prototype always cuts between stops; the camera move is for the real build.

## Three claim shapes

A wide question ("How did the attackers get so much access to the festival?") is split into claims, and **every claim is one of three shapes**. The working screen shows Plumb doing it: each claim streams in with a shape tag, and a "Reading it as" row counts them.

| Shape | What it answers | Readout | Dials | On the map |
|---|---|---|---|---|
| **Physics** | Could this happen in this world? Flight, fall and energy, and **logistics**: route and time, flow and throughput, sight and sound | A computed metric and how far it had to be pushed | Assumptions: speed, start point, a road open or closed | The computed result: the route at its dials, a flow, a sight line |
| **Evidence** | Which explanation fits what was seen? | The matrix | None. "Suggest another explanation" | Where each piece of evidence came from |
| **Precedent** | How unusual is this, compared with documented cases? | A **range** from cited cases, and where the claim falls in it | Which cases count (filters) | Quiet: the place, nothing computed |

- **Logistics is Physics.** A route claim is a trajectory on roads; a flow is a rate through gates; a sight line is geometry over terrain. They use the same bob, dials, flip point and "Holds here" preset, and draw their result on the place. A fourth shape would teach the same thing twice.
- **Precedent never Breaks.** Comparable cases can show that something has happened, never that it can't. Its verdicts are Holds (inside the middle half), Strained (outside it) and Can't tell (fewer than three cases).
- **A bare question with no claim** ("How long is the drive from Wendmere?") gets an answer with its assumptions and dials, and **no bob**: there is nothing to hold or break.
- **A judgement** ("who is to blame") is not a claim. Plumb lists the checkable facts it rests on and leaves the judgement to the person.

## Components

### Plumb bob

The brand mark and the status indicator: a **hanger**, a **line**, a **bob**, and a **true mark** where a true bob would land. The reading is how far the tip misses the mark.

**Large (above 48 px), viewBox 0 0 100 100.** Pivot P = (50, 8). Hanger (36, 8)→(64, 8), stroke 4, `ink`. Line L = 46, stroke 2.5, `ink-2`. In bob-local coordinates the knob is (−3,0) (3,0) (3,4) (−3,4) in `ink-2`, the body (−10,4) (10,4) (10,10) (0,34) (−10,10) in the verdict colour. True mark (36, 95)→(64, 95) with a notch (50, 91)→(50, 98), `ink-3`. A local point maps to `(Px + (L+y)·sinθ + x·cosθ, Py + (L+y)·cosθ − x·sinθ)`. **Geometry is computed per angle, never a rotate transform**, so it draws the same where transforms are ignored. The uncertainty arc is radius 80 about P, θ±s, stroke 5, verdict colour at 30%.

**Angles.** Each claim has a score s and threshold H (s ≥ H holds, 0 ≤ s < H strained, s < 0 breaks). Holds 0–7°, Strained 10–28°, Breaks 38° ±12° swing, Can't tell 0° ±22° slow swing with a hollow body.

**Small (48 px and below), viewBox 0 0 24 24.** Four fixed silhouettes: Holds 0°, Strained 20°, Breaks 42°, Can't tell 0° hollow with a ±30° arc. Pivot x = 12 − 8.1·sinθ so a lean stays in its box. **At 32 px and below the bob never stands alone**: it sits in a chip with the word, because Strained versus Breaks at a glance relies on colour and angle. At 16 px use the word only. Native: one Rive file, `bob.riv`, inputs `angle`, `swing`, `verdict`.

### Verdict chip and claim row
**Chip**: 28 px, `rounded-full`, wash ground, verdict text 13/600, a 24 px bob, the word. Never a button. **Claim row**: at least 64 px; a numbered ring (28 px, verdict border) · title (`base`/600) · where the difficulty lies (`sm`, `ink-2`) · **shape tag** and source count (`xs`) · chip and chevron. States: rest, pressed (`surface-2`), checking (a swinging hollow bob, "checking").

### Dial
Push one assumption and watch the claim respond. Top to bottom: name (`sm`/600) and value (`lg`/700); status line ("As reported", "+20 km/h from reported", or in `breaks` "Beyond the measured range"); **track**: a `−` stepper, 24 pressable segments shaped by zone (possible 20 px, beyond 10 px), a `+` stepper, a 2 px `ink-2` reported tick and a 26 px `ink` thumb; **presets**: *Reported*, *Limit*, and *Breaks here* / *Holds here* (the nearest value that flips the claim, solved by Plumb). Tap only; drag is a web enhancement; arrow keys step the `slider`. Phones show one dial at a time, picked with pills (• marks a moved one).

**Choice dial**, for assumptions that aren't numbers (which station, is Ridge Road open): a row of option pills. The reported option says "· reported"; an option outside what's documented says "· beyond" and takes the `zone-beyond` fill, so the readout's "past the edge" rule works unchanged.

### Readout
Above the dials, fixed while they scroll: a 64 px bob, a chip, the metric (`2xl`) and one sentence. States: *at reported* ("It only holds if the car averaged 120 km/h, 40 km/h faster than the inquiry's estimate"); *pushed, not flipped* ("Still strained… the uncertainty is real"); *flipped inside possible* ("You broke it inside what's possible", with **Save this break** and **Reset**); *flipped only past the edge*. A claim that breaks as reported mirrors every string: *Try to save it*, *Holds here*. A precedent readout adds an **Estimate** tag and shows a range ("3–40 weeks · documented range · 8 cases"), never a single number.

### Precedent strip
A horizontal scale (0 to the longest case) with each documented case as a numbered 20 px circle at its value, the **middle half as a band**, the median as a tick, and the claim's reported value as a mark labelled "reported". Below it, the filters as pills ("Groups of 2 to 6", "Same country only", "Since 2015"), then the cases: duration, country, year, group size and the court or inquiry record that dated it. A filtered-out case stays listed in `ink-3`, "not counted with these filters". Then **What would narrow it** and **Under these assumptions**, which always includes "Never Breaks". **It shows how long, never how**: no case carries a method, a supplier, a quantity or a step, and Plumb refuses precedent questions that ask for one.

### Sheet, panel and omnibox
**Sheet**: `surface`, 1 px border, radius 24, inset 8; a handle (40 × 4 in an 88 × 44 pressable that cycles detents), a head that doesn't scroll, a divider, a scrolling body. The panel is the same without the handle. **Omnibox**: 56 px, radius 16. Input: a 28 px bob, "Ask the world anything, or paste a link", the avatar (a go arrow once you type). In a case: back, the original question in `ink-2`, share. Working: close, then the query. Offline: "Offline. Clips still save."

### Moment stamp
A floating `surface` box, radius 16, 1 px `rim`: a clock icon, the moment (`sm`/700, "16:40 · Sat 14 Jun 2025") and a **vintage line** (`xs`, `ink-2`: "Imagery 11:02 same day · Map Mar 2024"). That one line is how data age stays visible without clutter: the two sources that dominate the picture, by date. Tap opens Time. On phones it sits under the omnibox in the same column and hides at the full detent; on desktop it floats at the top-left of the globe area. *Gap*: a hollow bob replaces the clock and the line reads "Nothing on record here before mid-2019". *Loading*: "Finding the moment…" with the clock.

### Time tape
One control at two scales, chosen with pills (**Hours of the event** · **Years of the place**). A 44 px track of pressable segments, 10 minutes or half a year each, whose **height is the coverage**: 20 px *pictured* (imagery or footage exists), 10 px *described* (only words: a timeline, a report), and a 2 px line for *nothing on record*. A gap is drawn, never smoothed over. Numbered 20 px **marks** sit on the tape at each claim's moment (C for the case day). Then a stepper pair (±10 min, ± half a year), presets (*Case moment*, *First police*, *Site cleared*; *Case day*, *Earliest data*, *Before any data*), and a legend. Moving it moves the shadows, the positions shown on the place and the stamp. Arrow keys step it.

### Compare two dates
Two dates on one place, split by a **divider** across the globe: A on the left, B on the right, each side labelled with its date. Tap anywhere to move the divider (drag on the web). In the sheet: a row of date pills for each side (only dates with data are offered), **Left only · Split · Right only**, then a list of **what changed** between them, each with how it is known and how precisely ("Gone: old barn · map survey 2023, some time after Jul 2021"). On the place, added things are outlined solid `reported-lit`, gone things dashed `context-lit`. *A side in a gap* shows the unknown outline and "nothing on record" instead of borrowing the nearest year.

### Layers, case features and sources
**Layers** has two groups. *The place*: imagery, terrain, buildings, roads, permanent fences and gates, shadows, labels. *This case*: the features the case adds (a temporary site, a route, positions from a timeline). Every row is a switch, the source with its date, a source badge and its licence in one line. **A case feature can't exist without a source and a precision** ("fence to about 5 m"); it is drawn in `reported-lit` with a `[n]` source label, and its precision shows as a dashed ring when it matters. **Sources and licences** lists everything on screen now: what it is, its date, its licence, and whether that licence allows video export. The map's credit line ("© OpenStreetMap contributors · Sources") is always on, can't be switched off, and opens this list.

### Analyst log
What the analyst did, in the order a person needs it: **Check this first** (where a human should look, each with what to open), **Draft claims**, **Couldn't find** (sources that would matter and aren't public), **Ran** (each check and its inputs) and **Read** (each source, and how much of it). A driver switch (Plumb's analyst · your agent) shows who is working; while running the head says "drafting the case · step 3 of 4" with **Stop**. **Draft state**: every claim it writes carries a tag, "Draft · 0 of 3 sources opened", with an **Open** button per source. When all are opened the tag becomes "Checked by you". A draft can't be shared as a finding, saved as a break or exported. *Error*: "The analyst stopped: the inquiry PDF wouldn't open. Nothing after step 2 was drafted." **Try again**, **Read it yourself**.

### Your agent (setting)
Profile → Analyst: **Plumb's analyst**, **My own agent**, **Nobody, I'll read**. For your own agent: (1) the MCP server address with **Copy**; (2) **Create a token**, shown once ("Plumb keeps only a fingerprint of it"); (3) what it may do, as switches: read cases and clips, ask new questions, run checks and move dials, write drafts. A locked row says what it may never do: **publish, share or save a break**. Then *Connected* (its name, last call, calls today, **See its calls**, **Disconnect**) or *Waiting for your agent's first call…*, with the refused-token fix. A footnote says your agent's provider sees what your agent reads.

### Walkthrough player
A case played as **stops**. Each stop is a camera, a moment, the claim's dials, a caption (`base`), "Under these assumptions" and its sources. **Phone**: full-bleed place, a progress row of pressable segments (44 px tall, 4 px bars in `on-globe`) at the top with close and "Larkmoor · fictional · 1:00", and a caption card at the bottom: "1 of 6", the stop title, a **Simulation, not footage** tag, the caption, assumptions, sources, then previous · play/pause · next and **Open the case**. **Desktop**: the stop list in the panel and the caption card over the globe. *Hard case*: the content note is on the first stop. *Loading*: the place draws from the stamp outward with "Loading stop 1 of 6". *A stop whose data is gone*: "This stop's imagery is no longer available. The claim and its dials still are."

**Editing**: the stops as cards, each with its caption, a locked line of what is always shown (assumptions, moved dials, sources), move earlier and later, and **Edit words**. The analyst can draft the stops from the case's claims in the order they happened; a person edits the words, and the facts come from the claims. **Add a stop from a claim** ends the list.

### Export video
Shape (9:16 · 16:9 · 1:1), imagery (only licences that allow video are offered; a source that forbids it says why), voice (captions only · read aloud), a **preview of one frame** for any stop, and **In every frame**, a locked list: *Simulation, not footage* · the moment, and the imagery and map dates · the verdict and its assumptions · **every moved dial and whether it left what's documented** · sources and the map credit · a link back to the live case. These are burned in and **can't be turned off**: a video travels without the app around it. *Progress*: a bar, the stop being drawn, **Cancel**. *Done*: the file and **Share**. *Error*: "Export stopped at stop 2. Nothing was saved. The commercial aerial imagery's licence doesn't allow video." with **Use the satellite pass**.

### Matrix, clip card, field instruments
**Matrix**: rows are evidence, columns hypotheses A to D (four 44 px glyph columns fit a phone). Cells are glyph and colour: dot `holds` fits, cross `breaks` doesn't, dash `ink-3` says nothing. Rows where every hypothesis gets the same mark say "doesn't tell them apart" in `ink-3`. A hypothesis is never "ruled out"; at most it has "1 against it". **Clip card**: kind, source, how it arrived, age, the quote, "N checkable claims". **Field instruments**: an instruction, one tap surface or viewfinder, at most two steppers, a readout with ± uncertainty, **Record** / **Use as an answer** (Flash to bang, Height by tilt).

### Globe overlays
Drawn by the globe view, not the DOM, in the *lit on dark* language.
- **Cased line**: a `casing` stroke 3.5 px wider, then the core; dashed lines get dashed casings. **Pin**: a 34 px disc, `casing` ring, 3 px verdict ring, `slate` centre, the claim number; 48 px hit area; overlapping pins pushed 40 px apart with a cased leader to their true place. **Label**: `slate`, 1 px `rim`, radius 6, 12/600; skipped if it would collide with one already drawn.
- **Trajectory and route**: reported 2 px `reported-lit`; computed 3.5–4 px in the verdict colour; context dashed `context-lit`. A route shows its start ("From Wendmere station · 17.5 km"), where it is at the claim's deadline ("At 15 min"), and the arrival pin with its minute.
- **Rings**: solid `reported-lit` for a known boundary, dashed verdict colour for a computed area, dashed `unknown-lit` for "check this".
- **On the place**: the temporary site in `reported-lit` with gate pins A to D; **a gap in a boundary** dashed `unknown-lit` ("No fence on the plan here [3]"); **a closure** dashed `unknown-lit` across the road ("Ridge Road · closed 13–15 Jun [4]"); positions from a timeline as dots that appear at their minute; **a year with no data** as a dashed `unknown-lit` frame over bare terrain. Every case-added label ends with its source number.
- **Globe padding**: each screen passes the insets of its floating surfaces (omnibox, stamp, sheet, caption) so the globe frames its focus in the visible area.

## Screen blueprints

Default detent in brackets. "Globe" is what the globe shows.

**First run** (half). Globe: the Earth at dawn, a cased plumb line hanging into it. Sheet: "Don't take it on trust." / "Hang any story on the real world, at the moment it happened, and push on it. Plumb shows where it holds, where it strains and where nobody knows yet. It never tells you what to believe." **Ask something**, **Open a sample case**, "No account needed to check things." Shown once; no carousel, no permission prompts.

**Home** (half). Continue (last case with its row of bobs), Try asking, Near you. *Empty*: three sample cases. *Offline*: "Offline. You can browse saved cases and clips."

**Asking: working** (half). The globe flies to the place; four steps tick off (reading the question, the place and the moment, splitting it into claims, checking each); claims stream in with a **shape tag** and a hollow bob that settles when checked; **Stop**, then **Open the case**. A part that is a judgement is listed last, in `ink-2`, as not a claim. *Error*: what happened, what wasn't done, what you can do ("Plumb couldn't read that page… **Paste the text instead**"). *Nothing checkable*: "This is opinion or prediction. Save it as a clip?"

**Case** (half). Globe: the path or place with numbered pins; the moment stamp. Head: title, summary, the row of bobs, counts, tabs (Claims · Other explanations · Unknowns). *Loading*: skeletons with swinging bobs. *Error*: "This case couldn't load. Your clips and dial settings are safe." **Try again**.

**Claim: try to break it / try to save it** (tall). Head: readout. Body: dial picker, dial, "Where the difficulty is", "Under these assumptions", sources, "N people found breaks here". *Can't tell*: no dials, a hollow bob, what would settle it.

**Claim: route and time** (half; Larkmoor, fictional). Globe: the place from above the valley, the route from the chosen station drawn at the current dials, the closure, "At 15 min" and the arrival pin. Head: **Physics · route** tag, the claim, the readout ("17 min · call to arrival · Breaks"). Body: *Try to save it* with Speed, Dispatch, Start (choice) and Ridge Road (choice). Moving any dial redraws the route. *Loading*: the reported route dashed while the road graph loads. *No road data*: "There's no road map here to route on. Plumb can only give a straight-line time." with the straight line dashed `unknown-lit`.

**Claim: estimate from precedent** (tall). Globe quiet: the place, nothing computed. Head: **Precedent** tag, the claim, readout with **Estimate**. Body: strip, filters, cases, what would narrow it, assumptions. *Too few cases*: Can't tell, "Fewer than three are left." *Empty*: "No documented comparable cases. Plumb won't estimate from none."

**Time: hours** and **Time: years** (half). The tape at that scale, the moment, what's pictured and described, and what each claim mark is. Years: when the year has no data, a card with a hollow bob, "Nothing on record here before mid-2019", and the place draws bare terrain in a dashed frame. **Compare two dates** (half): the divider, the date pills, the list of changes, and a note that a change is dated to the survey that found it, not to when it happened. *Loading*: each side's date shows "loading imagery…" until its tiles arrive.

**Place** (half). The close-range 3D place at the moment, shadows on. Body: Layers. **Sources and licences** (full): the list above. *Error*: a layer that fails to load stays listed, "Didn't load. The map is drawn without it.", and its switch turns off.

**Analyst** (full, panel on desktop). The log above. The place shows the draft's features, with the "check this" rings where the log points. **Your agent** (full): the setting above, in its *waiting*, *connected* and *refused token* states.

**Content note** (half, hard cases only). Before anything else: what happened in one plain sentence, what Plumb doesn't show, **Open the case**, **Not now**.

**Hard case: claims** (half). The content note line stays at the top of the head; then the five claims, each with its shape tag and chip, and "Each verdict means under these assumptions".

**Walkthrough** (raw; no sheet on phone), **Edit walkthrough** (full), **Export video** (full): as specified. On phone the export preview leads the body; on desktop it sits over the globe at full size.

**Unknowns**, **Other explanations**, **Clips inbox**, **Clip detail**, **Field** (around me, instrument, nearby question), **Profile**, **Sign in**, **Extension popup**: unchanged. Each has an empty state that says what to do next, and errors say what happened, what wasn't done, and what you can do.

**HarmonyOS text-first case.** No globe and no vector drawing: a server-rendered still of the place with overlays drawn in, wash boxes for verdicts, stepper rows for dials, the tape as segment boxes, the matrix in ● ✕ –. If a feature can't be expressed here, it is too dependent on the picture.

## Positioning

**One line.** *Plumb hangs any story on the real world, at the moment it happened, so you can push on it and see what holds.*

**Taglines.**
1. Don't take it on trust. Push on it.
2. Every story happened somewhere. Go and look.
3. Hang it on the world. See if it hangs true.

**First-run words.** "Don't take it on trust." Then the paragraph in the first-run blueprint. It flatters the person's scepticism instead of correcting it, and promises a method, not an answer.

**"The conspiracy theorist's toolkit."** It is a good line in the right room and a bad one everywhere else.
- **Where it works**: in the owner's own voice, outside the product: a launch post, a talk, an interview. Said as a reclaiming ("for people who've been called conspiracy theorists for asking"), it tells the people most often dismissed that this tool takes their questions seriously, and it is memorable because it is a little dangerous.
- **Where it backfires**: anywhere Plumb speaks. In the app, the store listing, onboarding, a verdict or a press kit it reads as either mockery or endorsement, and both lose half the audience. It also drags the product towards direction C, invites app-review trouble, and turns every Holds on an official account into a betrayal of the label. Plumb's own copy keeps the rule: **it never says "conspiracy" or "conspiracy theory"**.

## Hard subjects

Some cases involve deaths, attacks or disasters. The product doesn't change; the care does.
- **A content note comes first**, as its own screen and on the first stop of a walkthrough and the first frame of an export: what happened, in one plain sentence ("an attack in which 23 people were killed"), and what Plumb doesn't show.
- **No graphic media.** No images or footage of the harm itself, ever, including from sources. The place is shown as a place.
- **People are counted, not named or placed.** No names, faces, homes or positions of private individuals, victims or witnesses. Officials appear only as roles ("the first police car"). Plumb's own voice doesn't name attackers.
- **Plain, respectful words.** "Were killed", not euphemism or drama. No "tragedy", no "chilling", no exclamation.
- **The same four verdicts.** A hard case is checked exactly like any other; softer verdicts would be a different kind of disrespect.
- **Precedent shows how long, never how.** See the precedent strip.
- **Drafts can't be exported**, and the analyst can't publish, so nothing about a death leaves Plumb unread by a person.

The prototype's Larkmoor screens (content note, claims, route, precedent, walkthrough) are the reference.

## Copy voice

Plumb talks like a good surveyor: plain, specific and unbothered. It describes the measurement, never the person.

**Plumb says**: holds · strained · breaks · can't tell · under these assumptions · as reported · beyond what's been documented · inside what's possible · the uncertainty is real · what would settle it · try to break it · try to save it · nothing on record · pictured / described · draft · checked by you · estimate · documented cases · simulation, not footage · unusual, not unprecedented.

**Plumb never says**: debunked · fake · hoax · false · lie · misinformation · conspiracy / conspiracy theory · fact-check · true · proven · obviously · experts agree · ruled out · wrong · you're right · likely · probably (as a verdict) · footage (of a simulation) · AI found.

Sentences start with the claim, not with Plumb. Numbers have units and a comparison a person can feel. Illustrative data is labelled every time. The analyst's text is labelled as a draft until a person opens its sources, and is never introduced as "the AI says".

## What I rejected, and where I disagree

1. **Percentage likelihoods.** A probability needs priors we'd be inventing. Distance-to-break is honest and checkable.
2. **Try to break it needs a mirror**: *Try to save it* for claims that break as reported, plus *Breaks here* / *Holds here* presets that solve the flip point in one tap.
3. **The bob below 32 px** never stands alone; it sits in a chip with the word.
4. **A drag-only slider, field mode as a tab, carousels, streaks, leaderboards**: rejected as before. Counts per claim, never per person.
5. **Logistics as a fourth claim shape.** The brief reads route, sight, sound and throughput as a new kind of question. They are physics on the ground, and treating them that way gives them dials, flip points and map drawing for free. Three shapes, not four.
6. **Precedent with the full verdict scale.** Comparable cases can't show impossibility, so precedent never Breaks, and it shows a range, never a point. It is labelled *Estimate* everywhere it appears.
7. **A bob for every answer.** A bare question has nothing to hold or break; giving it a bob would invent a verdict.
8. **The analyst writing findings.** It writes drafts. A person turns a draft into a finding by opening the sources. Agents connected over MCP get the same rule, and can never publish, share or save a break.
9. **The toolkit label in the product.** It belongs in the owner's voice, not Plumb's.
10. **Walkthroughs as finished films.** A walkthrough is a door back into the live case: every stop opens the case at its dials, and every export links back. The honesty layer can't be switched off.
11. **A time slider.** A plain slider hides the most important thing about time, which is where nobody knows. The tape's coverage heights make gaps the first thing you see.
12. **Cut if time is short**: compare two dates (years scale alone carries most of it), the voice-over, Shadow clock and Walk & time, night on desktop. Keep the dials, the tape, the matrix and the unknowns.

## Native constraints checklist

- No gradients, shadows, blurs, masks or clip paths in the app tree. Elevation is a border. The globe and the place are a separate GPU view behind the app tree and may shade; the prototype's canvas stand-in for both sits outside `#app`.
- One radius per box. No per-edge borders: dividers are 1 px boxes.
- System font, no letter-spacing, no truncation control. Every string wraps.
- Flexbox and absolute insets only; no fixed, sticky or z-index: tree order layers globe, then stamp and sheet, then toasts.
- Transforms only for the decorative swing. Bob geometry is computed per angle.
- Every control works by tap: segments, tape, steppers, presets, pills, the detent handle, the compare divider (tap to place) and walkthrough progress. Drag is a web, globe or scroll-view enhancement only.
- The prototype obeys these rules inside `#app`. The review bar at the top is prototype chrome and does not.
