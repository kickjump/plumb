# Plumb design direction

Open [`prototype/index.html`](prototype/index.html) in any browser. It is one file with no network requests. Use the bar at the top to jump between the 25 screens and states, switch between 390×844 and 1440×900, and toggle night, reduced motion and the sun (a fixed illustrative instant, or now). `[` and `]` step through the screens. Every number in it is **illustrative sample data**, not a verified fact about any flight.

## The idea

Plumb is a surveyor's instrument for stories. A plumb bob is how builders have checked "is this true?" for four thousand years: you hang a weight on a line and see whether the wall agrees with gravity. Plumb hangs a reported event on a real globe and lets gravity, energy and evidence pull on it. It never says *false*. It says *this hangs true*, *this leans*, or *this falls*, and it always gives the reason. Then it hands you the dials. Instead of being told you are wrong, you are invited to break the claim yourself. You either learn why it holds, or you find the place where the real uncertainty is.

### Principles

1. **The world is the page.** The globe is always there, and every claim has a place on it. Panels float over it and never replace it. The globe is photographic, as realistic as we can make it, and never an illustration.
2. **Hand over the dials, not the verdict.** Every physics finding comes with the assumptions it rests on, as controls you can push. A verdict only means something if you could have moved it.
3. **Measure distance, not belief.** Plumb reports how far reality had to be pushed ("37% less thrust than any engine has made"), never a percentage chance of truth. A percentage implies a probability model that we don't have.
4. **What we don't know is content.** Unknowns, gaps between explanations, and evidence that would settle a question are shown as prominently as the findings.

## Three directions considered

**A. Surveyor's atlas over a photoreal Earth (chosen).** Paper-and-ink instrument panels floating over a globe that is as realistic as we can make it: black space, a sunlit Earth at its real sun position with a soft terminator, city lights on the night side, a thin scattering atmosphere, and real imagery when you zoom in. Ink type, and one survey-tape orange reserved for "breaks". The UI borrows from field instruments: graduated tape tracks, plumb lines and true marks. It reads as a field notebook laid over a satellite photograph: calm, careful and physical, and it flatters measurement rather than drama, which is the tone a sceptical reader trusts. **The photoreal globe is a hard requirement of the product, not a style choice of this direction. Every direction must keep it.**

**B. Mission control.** A dark telemetry dashboard: dark panels over a dark globe, telemetry type, glowing traces. It looks exciting and it is the obvious answer. Rejected: it is the dark UI everyone ships. It frames every case as spectacle, it makes "Breaks" look like an alarm, and dark panels melt into dark imagery, leaving nothing for the eye to hold. It also leans on glows and gradients, which native cannot draw. The lit globe with a terminator is not what we reject. It is kept.

**C. Evidence board.** Cases as dossiers, claims pinned to cork, string between evidence. It is a strong metaphor for narrative events. Rejected: it is the visual language of conspiracy content. It would tell the audience Plumb most wants to reach that it is playing their game, and it would tell everyone else that it is mocking them.

Night is a full second palette of A (for use after dark and for people who prefer it), not a separate direction. Paper is the default (see *Default theme*).

## Information architecture

```
Globe (always)
├── Omnibox ── ask or paste ──► Working ──► Case
│                                          ├── Claims ──► Claim (try to break it / try to save it)
│                                          ├── Other explanations (matrix)
│                                          └── Unknowns
├── Sheet: Continue · Try asking · Near you · Clips
├── Locate button ──► Around me (field mode)
│                     ├── Instruments: Flash to bang · Height · Shadow clock · Walk & time
│                     └── Asked near you ──► Question ──► Answer with an instrument
├── Clips ──► Clip ──► Case
└── Avatar ──► Profile · Sign in · Settings
```

**Phone.** No tab bar. Maps already taught everyone this layout: a search field at the top, a sheet at the bottom, and a locate button that zooms the globe to where you are. Field mode is not a mode switch. It is what the globe shows when you zoom all the way in to yourself. Back in the omnibox always goes up one level of the tree above, never through history. Sheet detents are `peek` (196 px), `half` (54%), `tall` (64%, claims only) and `full`. You change them by tapping the handle; dragging is a web and scroll-view enhancement.

**Desktop and the web at 760 px and wider.** The sheet becomes a 440 px panel docked left with a 16 px inset, and the omnibox moves inside its top. The matrix widens the panel to 620 px. The globe takes the rest and frames its focus inside the uncovered area (see *globe padding* below). Map controls float bottom-right. Keyboard: `Enter` submits, arrows nudge a focused dial, `Esc` goes back.

**Extension.** One popup at 360 px: the page, the claims Plumb found on it with checkboxes, a collection picker, and **Clip**. A selection on the page is clipped as a quote. After clipping, the popup offers **Check now** (opens the clip in Plumb) or **Done**. No case work happens in the popup.

**Share sheet (phone).** It is the extension's popup as a native share extension, with the same anatomy.

**HarmonyOS.** Same tree, text-first (see the last screen blueprint).

## Visual system

All values are copy-ready. Contrast ratios are WCAG 2.x against the surface the token sits on. Define the tokens as named Tailwind theme colours (`theme.extend.colors`) so that classes read `bg-paper`, `text-holds` and so on. The "nearest stock" column is for quick sketches only.

### Colour: paper (light, default)

| Token | Hex | Role | Contrast | Class | Nearest stock |
|---|---|---|---|---|---|
| `paper` | `#ECE8DE` | Ground where there is no globe (HarmonyOS, the extension page, a loading screen). Not the globe's backdrop | — | `bg-paper` | `stone-200` |
| `surface` | `#FBFAF6` | Sheets, panels, cards, omnibox | — | `bg-surface` | `stone-50` |
| `surface-2` | `#F2EEE5` | Insets, skeletons, pressed rows | — | `bg-surface-2` | `stone-100` |
| `line` | `#CFC8B8` | Dividers and resting borders (decorative) | 1.6 on surface | `bg-line` `border-line` | `stone-300` |
| `edge` | `#8A8374` | Control outlines: buttons, steppers, checkboxes | 3.6 on surface | `border-edge` | `stone-500` |
| `rim` | `#8A8374` | Border of a surface floating over the globe | 3.6 on surface, 3.2 on snow | `border-rim` | `stone-500` |
| `ink` | `#1B1A17` | Primary text, primary button fill, dial thumb | 16.7 on surface | `text-ink` `bg-ink` | `stone-900` |
| `ink-2` | `#57534A` | Secondary text, bob line, reported tick | 7.3 on surface | `text-ink-2` | `stone-600` |
| `ink-3` | `#6B665C` | Tertiary text, metadata, true mark | 5.5 on surface, 4.9 on surface-2 | `text-ink-3` | `stone-500` |
| `holds` | `#1D5A77` | Verdict Holds, "fits" | 7.2 on surface, 6.1 on its wash | `text-holds` | `cyan-900` |
| `holds-wash` | `#DDE9EF` | Holds chip ground | — | `bg-holds-wash` | `sky-100` |
| `strained` | `#7D5200` | Verdict Strained | 6.5 on surface, 5.5 on its wash | `text-strained` | `yellow-800` |
| `strained-wash` | `#F4E5C6` | Strained chip ground | — | `bg-strained-wash` | `amber-100` |
| `breaks` | `#AE3410` | Verdict Breaks, "doesn't fit" | 6.1 on surface, 5.0 on its wash | `text-breaks` | `orange-800` |
| `breaks-wash` | `#F7DED4` | Breaks chip ground | — | `bg-breaks-wash` | `orange-100` |
| `unknown` | `#5A574F` | Verdict Can't tell | 6.9 on surface, 5.7 on its wash | `text-unknown` | `stone-600` |
| `unknown-wash` | `#E7E4DD` | Can't tell chip ground | — | `bg-unknown-wash` | `stone-200` |
| `zone-possible` | `#E2DCCD` | Dial: possible zone | thumb 12.7 on it | `bg-zone-possible` | `stone-200` |
| `zone-beyond` | `#F1CDBF` | Dial: beyond possible or measured | thumb 11.8 on it | `bg-zone-beyond` | `orange-200` |
| `on-ink` | `#FBFAF6` | Text on ink buttons | 16.7 | `text-on-ink` | `stone-50` |
| `on-globe` | `#F4F1E8` | The OS status bar and home bar drawn over the globe (both themes) | 18.6 on space | `text-on-globe` | `stone-100` |

### Colour: night

| Token | Hex | Contrast | | Token | Hex | Contrast |
|---|---|---|---|---|---|---|
| `paper` | `#101213` | — | | `holds` | `#86BDD9` | 8.4 on surface |
| `surface` | `#1A1C1E` | — | | `holds-wash` | `#1F3440` | 6.3 |
| `surface-2` | `#24272A` | — | | `strained` | `#E3B35C` | 8.9 |
| `line` | `#3A3E41` | 1.6 | | `strained-wash` | `#3A2E17` | 6.9 |
| `edge` | `#7C8186` | 4.4 | | `breaks` | `#F28F69` | 7.3 |
| `ink` | `#EEEAE0` | 14.2 | | `breaks-wash` | `#40241A` | 6.0 |
| `ink-2` | `#B5B0A5` | 7.9 | | `unknown` | `#ADA99F` | 7.3 |
| `ink-3` | `#9C978C` | 5.9 | | `unknown-wash` | `#2E2F30` | 5.7 |
| `zone-possible` | `#34383B` | thumb 9.9 | | `zone-beyond` | `#4A2A1F` | thumb 10.7 |
| `rim` | `#6E7479` | 3.6 on surface, 4.4 on space | | | | |

**Rules.** These verdict colours are for text and chips on panels. On imagery they would vanish, so the globe has its own (see *The globe layer*). Verdict colours are reserved for verdicts and for fits or doesn't fit; nothing else is orange. A verdict always shows a word, and always a bob shape, so the colours never carry the meaning alone. The two dial zones are only 1.1:1 apart in contrast, so they also differ in shape: possible segments are 20 px tall and beyond segments are 10 px.

### Default theme: paper

I put both palettes over the globe at 390×844 and 1440×900 (the prototype's Night button) and chose **paper**.
1. A night panel on a dark globe is the mission-control look we rejected, and it dissolves into it: a night `surface` is 1.2:1 against space and against night ocean, so it needs a rim just to exist. A paper panel is 20:1 against space and stays distinct however much of the globe it covers.
2. It keeps the identity. Ink on paper over a photograph is the one thing no other globe app does, and it is what makes the globe, the only photographic thing on screen, the first thing you see.
3. Long claims, dials and the matrix read better dark on light, and field mode is outdoors in daylight.

The cost is real: a bright sheet is glaring after dark and covers half a phone. Night is one tap (Profile → Appearance), and field mode should offer it after sunset. We do not follow the system setting by default.

### The globe layer

**The Earth** is drawn by the GPU globe and is not a token: black space; a sunlit sphere at the real sun position (declination from the date, subsolar longitude from the UTC time); a soft terminator; a dark night side with city lights; ocean with sun glint and shallow-water tone; land with relief and biome colour; a thin blue limb from a scattering atmosphere; real aerial imagery at street level and satellite imagery above. No clouds by default. The prototype draws a procedural stand-in outside `#app`, where gradients are allowed, calibrated against orbital photographs (navy ocean, tan, olive and rust land, a pale-blue limb). Nothing in the app tree may assume the globe is pale.

**Overlay colours** are theme-independent, because the imagery behind them does not change with the theme. Everything the globe layer draws is *lit on dark*: a bright core inside a near-black casing, as cartographers case roads. The casing carries a mark over snow, glint and sand. The core carries it over night ocean and space.

| Token | Hex | Role | Contrast on casing / night ocean |
|---|---|---|---|
| `holds-lit` | `#86BDD9` | Holds | 9.8 / 9.7 |
| `strained-lit` | `#E3B35C` | Strained | 10.4 / 10.2 |
| `breaks-lit` | `#F28F69` | Breaks | 8.5 / 8.4 |
| `unknown-lit` | `#D2CEC3` | Can't tell, drawn dashed | 12.8 / 12.5 |
| `reported-lit` | `#F4F1E8` | The reported path, plumb line, known boundaries, "you" | 17.8 / 17.4 |
| `context-lit` | `#C9CDD0` | Context paths, dashed | 12.5 / 12.3 |
| `casing` | `#06080A` | Casing, outer ring of a pin | 17.1 on snow, 10.9 on glint, 8.4 on desert |
| `slate` | `#101315` | Label and close-up fill, pin centre | 15.5 for text `#EEEAE0` |

The paper verdict colours are only 2.6 to 3.1:1 on night ocean, which is why the overlay verdicts are the night tones in both themes. **Worst case:** a cased line is weakest on a mid-grey that is neither bright nor dark. Over dusk asphalt (`#5F646C`) the weakest line is 3.4:1, at the 3:1 non-text floor, and every other ground tested is 4.2:1 or better (10.9 on glint, 8.4 on desert and night ocean, 17.1 on snow). Pins carry a number and every verdict has a bob shape, so colour never works alone. The prototype's *globe overlays on any imagery* screen draws all of it over eight backgrounds with live ratios.

### Type

The system font only (San Francisco, Roboto, Segoe UI, HarmonyOS Sans), with no letter-spacing. Hierarchy comes from size, weight and the three inks. Numbers in readouts use tabular figures on the web; native falls back to proportional, which is acceptable.

| Step | Size / line | Weight | Use | Tailwind |
|---|---|---|---|---|
| `xs` | 12 / 16 | 400–600 | Metadata, legends, labels | `text-xs` |
| `sm` | 14 / 20 | 400–700 | Body in sheets, rows, readout sentences | `text-sm` |
| `base` | 16 / 24 | 600 | Claim titles, inputs, buttons | `text-base` |
| `lg` | 18 / 24 | 700 | Dial values, section titles | `text-lg` |
| `xl` | 20 / 28 | 700 | Case title | `text-xl` |
| `2xl` | 24 / 32 | 700 | Readout metric, first-run headline | `text-2xl` |
| `4xl` | 36 / 40 | 700 | Instrument readouts | `text-4xl` |

Weights: `font-normal`, `font-medium`, `font-semibold`, `font-bold`. Never set text below 12 px.

### Spacing, size, radius

- **Spacing** on a 4 px grid: 4, 8, 12, 16, 24, 32, 48 → `p-1 p-2 p-3 p-4 p-6 p-8 p-12` (`gap-*`, `m-*` the same). The sheet gutter is 16 (`px-4`). Floating surfaces sit 8 px (phone) or 16 px (wide) from the screen edge.
- **Touch targets**: 44 × 44 minimum (`min-h-11 min-w-11`). Pills are 36 px visually inside a 44 px pressable.
- **Radius**, one per box: 3 (track segments, `rounded-sm`), 8 (small tags, `rounded-lg`), 12 (buttons, insets, steppers, `rounded-xl`), 16 (cards, omnibox, `rounded-2xl`), 24 (sheet and panel, `rounded-3xl`), full (pills, chips, avatars, `rounded-full`). The sheet floats with all four corners rounded instead of only the top two, because native has no per-corner radius. The floating sheet also reads better over a globe.
- **Elevation** without shadows: a floating surface is `surface` with a full 1 px `rim` border, never `line`, which vanishes on imagery. On dark imagery the fill carries the edge in paper (20:1 against space) and the rim carries it in night (4.4:1 against space, where the night fill is only 1.2:1). On bright imagery (glint, snow) the paper rim carries it (3.2:1 on snow) and the night fill does (9.3:1 on glint). Cards and dividers inside a panel still use `line`. Stacking is tree order.

### Motion

| Token | ms | Easing | Use | Tailwind |
|---|---|---|---|---|
| `press` | 120 | ease-out | Pressed state | `duration-100` |
| `quick` | 200 | ease-out | Dial thumb, chip swap, toast | `duration-200` |
| `sheet` | 320 | cubic-bezier(.2,.8,.2,1) | Sheet detent change | `duration-300` |
| `settle` | 600 | ease-out | Bob settling into a new lean (Rive) | `duration-500` |
| `swing` | 1600 / 3200 | ease-in-out, loop | Breaks / Can't tell swing (Rive) | — |
| `flight` | 1400 | ease-in-out cubic, with a camera hop | Globe flying to a claim (the globe view owns it) | — |

All motion is declarative: CSS transitions on the web, enter and exit transitions on native, and the bob's swing inside its Rive state machine. **Reduced motion** (the system setting or Profile → Motion): no swing (the arc shows the range statically), the globe cuts instead of flying, and sheets snap. Nothing is lost, because every animated state also has a static drawing.

## Components

### Plumb bob

The brand mark and the status indicator. Built from four parts: a **hanger** (a horizontal bar at the pivot), a **line**, a **bob**, and a **true mark** (a short horizontal line with a centre notch) at the point where a true bob would land. The reading is how far the tip misses the mark.

**Large construction (above 48 px), viewBox 0 0 100 100.** Pivot P = (50, 8). Hanger from (36, 8) to (64, 8), stroke 4, `ink`, round caps. Line length L = 46, stroke 2.5, `ink-2`. In bob-local coordinates (x across the line, y along it from the end of the line), the knob is a polygon (−3,0) (3,0) (3,4) (−3,4) in `ink-2`, and the body is (−10,4) (10,4) (10,10) (0,34) (−10,10) in the verdict colour. The true mark is (36, 95)→(64, 95), stroke 2, plus a notch (50, 91)→(50, 98), both `ink-3`. A local point (x, y) maps to screen as `(Px + (L+y)·sinθ + x·cosθ, Py + (L+y)·cosθ − x·sinθ)`. **Geometry is computed for each angle; it is never a rotate transform**, so it draws the same on Windows, Linux and HarmonyOS, where transforms are ignored. The uncertainty arc is a circle arc about P with radius 80, from θ−s to θ+s, stroke 5, the verdict colour at 30% opacity.

**Angle mapping.** Each claim has a score s and a threshold H (s ≥ H holds, 0 ≤ s < H strained, s < 0 breaks). The angles are: Holds 0–7° (closer to 0 the more room there is), Strained 10–28°, Breaks 38° with a ±12° swing, and Can't tell 0° with a ±22° slow swing and a hollow body.

**Small construction (48 px and below), viewBox 0 0 24 24.** The bob snaps to four fixed silhouettes rather than a continuous lean: Holds 0°, Strained 20°, Breaks 42°, and Can't tell 0° with a hollow body and a ±30° arc. Pivot x = 12 − 8.1·sinθ, so a leaning bob stays inside its box. Hanger ±5 at y 3 (stroke 2). Line L = 8 (stroke 1.5). Body (−4.5,0) (4.5,0) (4.5,2.5) (0,10) (−4.5,2.5). True mark ±6 at y 22.5 (stroke 1.5), centred under the pivot, so a lean visibly misses it.

**Native.** One Rive file, `bob.riv`, with inputs `angle` (number), `swing` (number) and `verdict` (enum). It animates the settle and the swing on every platform, HarmonyOS included. The static vector paths above are the fallback and the icon set.

**Does it work at 24 px?** Honestly: as four glyphs, yes; as a measurement, no. At 240 px the lean is a reading: you can see a claim go from 4° to 9° as you push a dial, and the swing is a lovely way to show uncertainty. At 24 px the four silhouettes are distinct when side by side (see the specimen screen). Hollow-with-arc is the clearest, and Holds versus Breaks is obvious. **Strained versus Breaks alone, at a glance, relies on colour and angle**, and someone with a colour-vision deficiency will hesitate. So at 32 px and below the bob never stands alone: it always sits in a chip with the word. At 16 px it stops working, so use the word only. The row of five 24 px bobs on a case ("the wind chime") works because the reader compares them to each other, not to a reference.

### Verdict chip
28 px tall, `rounded-full`, wash background with verdict-colour text 13/600, a 24 px small bob, then the word. States: static only. A chip is never a button; the row around it is.

### Claim card (row)
A pressable row, at least 64 px tall: a numbered ring (28 px, 2 px verdict border, the claim number in the verdict colour) · title (`base`/600) · one line on where the difficulty or the uncertainty lies (`sm`, `ink-2`) · place and source count (`xs`, `ink-3`) · a verdict chip and a chevron in a column that never shrinks. States: rest, pressed (`surface-2`), loading (a swinging small bob, skeleton bars, "checking"). Dividers are 1 px boxes inset to the text.

### Dial
Purpose: let anyone push one assumption and watch the claim respond. Anatomy, top to bottom:
1. Name (`sm`/600) and current value (`lg`/700, tabular).
2. Status line (`xs`): "As reported", "+20 km/h from reported", or in `breaks` colour "Beyond the measured range".
3. **Track**: a `−` stepper (44 × 44), 24 pressable **segments** in a row, and a `+` stepper. Segments are coloured, and shaped, by zone: possible (20 px tall) or beyond (10 px). Tapping a segment sets the value to that segment's centre. This needs no tap coordinates, so it is fully native. A 2 px `ink-2` **reported tick** crosses the track, and a 26 px `ink` **thumb** with a 3 px surface ring marks the current value, moving on a 200 ms transition.
4. **Presets**: pills for *Reported*, *Limit* (the edge of the possible zone in the direction that matters), and *Breaks here* or *Holds here* (the nearest value that flips the claim, solved by Plumb). The third pill is the fastest way to the insight and works with one tap.

Enhancements: drag along the track on the web. On native, a horizontal scroll view can act as a tape measure under a fixed centre line, since drag works inside scroll views; it is optional. Keyboard: the track is a `slider` and arrow keys step it. On phones a claim shows **one dial at a time**, chosen with pills ("Wind · Propellant · Engines", where a • marks a moved dial), so the bob, the globe and the dial are all visible at once. On wide screens all dials are listed.

### Readout (the header of a claim)
Sits above the dials and stays put while they scroll. It holds a 64 px bob (live angle and swing), a verdict chip, the metric (`2xl`) with its unit, and one sentence. Its states:
- **At reported values**: "It only breaks if the engines made 37% less thrust than reported, beyond the measured range."
- **Pushed, not flipped**: "Still strained. It only breaks if the crosswind was 20 km/h stronger than reported. That is still possible, so the uncertainty is real." If the remaining push leans on a dial already past its edge, it says so.
- **Flipped inside possible**: "You broke it inside what's possible." It names what moved and what evidence would settle it, and offers **Save this break to the case** and **Reset**.
- **Flipped only past the edge**: "You broke it, but only past the edge. Thrust per engine is beyond the measured range. Under known physics, the reported account holds."
- **For a claim that breaks as reported**, every string mirrors: *Try to save it*, *Holds here*, "You made it hold inside what's possible."

### Sheet (phone) and panel (wide)
A floating box: `surface`, a 1 px `line` border, radius 24, 8 px from the edges and above the bottom safe area. Its parts are the handle (a 40 × 4 grab bar inside an 88 × 44 pressable that cycles the detents), the head (does not scroll), a 1 px divider, and the body (a native vertical scroll view). The panel is the same minus the handle, with the omnibox inside. The sheet is composed from boxes, because native has no bottom-sheet component.

### Omnibox
A 56 px floating box, radius 16. **Input state**: a 28 px bob as the logo, a single-line text input ("Ask the world anything, or paste a link"; "Ask the world, or paste a link" under 420 px), and the avatar. Typing swaps the avatar for a go arrow. **In a case**: back, then the original question or link in `ink-2` (what you asked, not the title), then share. **Elsewhere**: back, the screen title, the avatar. **Working**: close, then the query. States: rest, focused (2 px `ink` focus ring on the web; native focus elsewhere), disabled while offline (placeholder "Offline. Clips still save.").

### Evidence matrix
Rows are evidence, columns are hypotheses labelled A to D. That fits a phone: four 44 px glyph columns take 176 px and leave about 180 px for the evidence text. Cells use glyph *and* colour: a filled dot (`holds`) for fits, a cross (`breaks`) for doesn't fit, and a dash (`ink-3`) for says nothing. **Rows where every hypothesis gets the same mark fade to 55%** and say "doesn't tell them apart". That is the point of the matrix: it shows which evidence separates explanations. Tapping a column letter highlights the column (`surface-2`) and shows that hypothesis's description and its tally. Below the matrix is a plain sentence on what separates them, what doesn't ("Nothing here tells A from B"), and what would, followed by **Suggest another explanation**. A hypothesis is never "ruled out". At most it has "1 against it".

### Clip card
A row with the kind, source, how it arrived (extension, share sheet, field mode), how long ago, the clipped title or quote (`base`/600), and "N checkable claims". Clip detail: the full quote; the extracted claims as composed checkboxes (a 24 px box, `ink` fill with a check path when on, a 2 px `edge` border when off), each tagged *Physics* or *Evidence*; **Check N claims** and **Keep for later**.

### Field instruments
Every instrument has the same anatomy: an instruction line, one big tap surface or viewfinder, at most two stepper inputs, a big readout with **± uncertainty**, and **Record** / **Use as an answer**.
- **Flash to bang**: a 160 px tap surface (first tap starts the clock, second tap stops it), an air temperature stepper (the speed of sound follows it), and a readout in km with an error that comes mostly from reaction time. Can drop a ring on the map.
- **Height by tilt**: a camera viewfinder with a horizon line that follows the tilt, a distance stepper ("walk it: Plumb counts steps from the base"), and the tilt angle. Height = eye height + d·tan θ, with an error band.
- Not mocked: **Shadow clock** (aim along a shadow; the sun's azimuth gives the time, or checks a claimed time) and **Walk & time** (walk a route to time it).

### Globe overlays
Drawn by the globe view, not the DOM, in the *lit on dark* language above, and listed here so the 3D team draws the same thing. The prototype's *globe overlays on any imagery* screen is the reference.
- **Cased line**: stroke the path twice, a `casing` stroke 3.5 px wider than the core (1.75 px each side), then the core. A dashed line gets a dashed casing 3.5 px longer per dash, so the dark track stays continuous. Round caps for solid lines, butt for dashed.
- **Pin**: a 34 px disc: a 2.5 px `casing` ring, a 3 px verdict ring in the `-lit` colour, a `slate` centre, and the claim number in the verdict colour (13/700). It echoes the numbered ring on a claim row. The hit area is 48 px. Near-me questions use `?` (`holds-lit` when answered, `strained-lit` when unanswered). **Pins that would overlap are pushed 40 px apart and keep a cased leader and a dot at their true place.**
- **Trajectory**: reported path 2 px `reported-lit`; the simulated path under the current dials 3.5–4 px in the verdict colour; context paths 2 px `context-lit` dashed 3/6. Altitude is exaggerated about 1.4× so it reads at globe scale, and the legend says so. The working state draws the reported path dashed 5/6.
- **Ring**: a solid 1.5 px `reported-lit` ring for a known boundary (the reach of the arms); a dashed 6/6 ring in the verdict colour for a computed area (drift, debris, distance to a flash). A ring that means metres is drawn at least 26 px across at the current zoom, not to scale, because to scale it vanishes under the pin.
- **You**: a `reported-lit` dot in a casing (never a verdict colour), inside a dashed `reported-lit` ring for the rough position.
- **Label**: a `slate` box, 1 px `rim`, radius 6, 12/600 text in `#EEEAE0` or the verdict colour. It flips to the left of its anchor near the screen edge. No halos, no shadows.
- **Close-up card**: when the physics is local (the catch), a 200 × 150 `slate` card with a `rim` shows a side view drawn by the globe layer. The real build replaces it with the 3D camera parked at the tower. On a phone its caption sits at the foot of the visible area so it never overlaps the card.
- **Globe padding**: every screen passes the insets of its floating surfaces, so the globe frames its focus inside the visible area (above the sheet, or right of the panel). The disc may run under the surfaces: on a phone it is about 0.44 of the screen width, so the Earth has presence.

## Screen blueprints

Each screen has its default detent in brackets. "Globe" is what the globe shows.

**First run** (half). Globe: the Earth lit from the east with the dawn terminator crossing it, and a cased `reported-lit` plumb line hanging from the top of the screen into it, a `holds-lit` bob, tip on the true mark. Sheet: "Hang any story on the world and see if it hangs true." One paragraph. **Ask something**, **Open a sample case**, "No account needed to check things." Shown once. No carousel and no permission prompts; location is asked for only when you first open field mode.

**Home** (half). Globe: your recent cases as ringed pins. Sheet: **Continue** (the last case with its row of bobs), **Try asking** (four examples, including a link), **Near you** (count of nearby questions). *Empty*: Continue is replaced by three sample cases. *Offline*: a banner row, "Offline. You can browse saved cases and clips."

**Asking: working** (half). Omnibox shows the query with ✕. Globe flies to the first place and draws the path as `reported-lit` dashes on a dark track while it loads. Sheet: four steps that tick off (reading the reports, finding statements, placing them, checking), then the claims stream in, each with a small bob that swings as Can't tell until its check finishes and settles. This is the loading state; it is never a spinner. **Stop** while running, **Open the case** when done.
*Error* (the link couldn't be read): "Plumb couldn't read that page. paywalled.example asks for a sign-in." Nothing was checked; offer **Paste the text instead**, **Try the link again**, and the extension. Other errors use the same pattern: what happened, what was not done, what you can do next. "Nothing in it can be checked" → "This is opinion or prediction; there's nothing physical or factual to test. Save it as a clip?"

**Case** (half). Omnibox: the original query. Globe: the full path with numbered pins, colliding pins pushed apart; tap a pin to open its claim. Head: title, one-line summary, the row of five bobs, verdict counts, "sample data" where it applies, and tabs (Claims 5 · Other explanations · Unknowns 4). Body: claim rows, then "Each verdict means *under these assumptions*." *Loading*: skeleton bars with swinging bobs. *Error*: "This case couldn't load. Your clips and dial settings are safe." **Try again**.

**Claim: try to break it** (tall). Globe flies to the claim and draws the simulation live from the dials. Head: the readout. Body: "Try to break it" and its legend, the dial picker (phone), the dial, "Where the difficulty is", "Under these assumptions", sources, and "N people found breaks here". The *strained* variant is the same, with the honest sentence that the uncertainty is real. **Try to save it** is the mirror for a claim that breaks as reported. *Can't tell*: no dials. A hollow bob swinging slowly, "There is no physics to push here", what would settle it, **Compare the explanations**, **See what can't be verified**.

**Other explanations** (full; 620 px panel on desktop). Globe: the debris ring. Head: case header with the tab selected. Body: the matrix as specified. *Empty*: "No competing explanations yet. Plumb lists them when the reporting disagrees, or when you suggest one."

**Unknowns** (full). One card per unknown: the question, chips for the claims it would move (tap to open), "Would settle it", "Who might have it", and **I have this** (attach a link, file or photo; files are stored by SHA-256 so anyone can check they weren't changed). *Empty*: "Everything this case depends on is public." That will be rare, and it is worth saying.

**Clips inbox** (full). Rows as specified; **Paste a link** in the head. *Empty*: a bob, "Save things to check later", how the share sheet and the extension work, **Get the browser extension**. *Loading*: skeleton rows. *Sync error*: "Clips from other devices will appear when you're back online."

**Clip detail** (full). Shown with the post "The tower catch was CGI. Look at the shadows…". Plumb extracts the shadow direction (physics: sun position), the flame bending against the wind (physics: plume against wind), and "computer-generated" (evidence: other explanations for the footage). The claim is taken seriously, not dismissed.

**Field: around me** (half). Globe at street level, drawn as aerial imagery, with you and the question pins. Head: one line and the instrument pills. Body: questions asked near you with their distance and answer count, then **Ask about something here**. *Location off*: "Plumb needs a rough location to show questions near you. Your exact position is never shown." **Allow rough location**. *Nothing nearby*: "No questions near here yet. Ask one."

**Field: instrument in use** (full). Flash to bang and Height, as specified. *No sensor* (desktop, a denied permission): "Height needs your phone's tilt sensor. You can still type an angle."

**Field: a nearby question** (full). The question, its distance and age; a summary card where the **bob's swing is the spread of the answers** ("4 measurements agree within 4 m"); each answer with its value, method and detail; **Answer with a measurement**, **Answer with a document or photo**. *No answers*: "No one has measured this yet."

**Profile** (full). Avatar, name, counts (cases, breaks found, answers). Settings as pill groups: Units, Appearance (Paper or Night), Motion, and nearby location (Off, Rough, Exact). Then Clips and Sign out.

**Sign in** (full). "Keep your cases and measurements." Continue with Apple, Continue with Google, and an email link. "Checking things never needs an account." "We never show your name next to a measurement unless you choose to."

**Extension popup** (360 px). As specified, with a success state. *Can't read the page*: "Plumb can't see this page's text. Select the part you want and clip it as a quote."

**HarmonyOS text-first case.** No globe and no vector drawing. A server-rendered static image of the same imagery, with the overlays drawn into it, stands in for the globe. Verdicts are wash boxes with the word. The bob appears where a Rive view fits (Rive is available on HarmonyOS). Dials become stepper rows whose 12 segments are plain boxes: the selected one is taller and `ink`, and possible and beyond segments differ in height. Everything else, including the matrix (boxes and text glyphs ● ✕ –), is unchanged. This is also the accessibility reference: if a feature can't be expressed here, it is too dependent on the picture.

## Copy voice

Plumb talks like a good surveyor: plain, specific and unbothered. It describes the measurement, never the person.

**Plumb says**: holds · strained · breaks · can't tell · under these assumptions · consistent with · as reported · the reported figure · beyond what's been measured · inside what's possible · the uncertainty is real · what would settle it · try to break it · try to save it · how far it had to be pushed · fits / doesn't fit / says nothing · we can't verify this.

**Plumb never says**: debunked · fake · hoax · false · lie · misinformation · disinformation · conspiracy / conspiracy theory · fact-check · true · proven · obviously · actually · experts agree · ruled out · wrong · you're right.

Sentences start with the claim, not with Plumb ("It only breaks if…", not "Plumb found that…"). Numbers come with units and a comparison a person can feel ("37% less thrust than reported"). Sample or illustrative data is labelled every time it appears.

## What I rejected, and where I disagree

1. **Percentage likelihoods ("83% likely").** The brief asks Plumb to "say how likely it is". I'd answer that with the verdict plus *how far reality had to be pushed*, not a probability. A probability needs priors that we'd be inventing, and the first person who checks the maths will be right to call it theatre. Distance-to-break is honest, checkable and more interesting.
2. **Decision 4, extended.** "Try to break it" is the best idea here and I kept it as the centre. It needs a mirror: when a claim *breaks* as reported, the dials should be **Try to save it**: what would have to be true for the account to work. That treats both audiences the same way, which is the whole point of the product. I also added **Breaks here**, a one-tap preset that solves for the flip point, so the insight is one tap away and dragging is optional. And saved breaks belong to the case, so the next person sees "3 people found breaks here".
3. **Decision 5, the plumb bob.** Keep it as the brand, the live readout, and the 24 px chip glyph. Don't use it alone as a status icon below 32 px (see above). It also gained a second meaning I didn't expect: the swing shows the **spread of measurements** on nearby questions, so it is the same symbol for uncertainty everywhere.
4. **Decision 1, a bottom sheet with only top corners rounded.** Native can't draw per-corner radii, so the sheet floats inset with all corners rounded. I think it is better anyway: it keeps the globe visible on every side.
5. **Decision 8, field mode as a separate tab.** Rejected. It is the globe zoomed to you (the locate button), so there is one world rather than two apps.
6. **Decision 7, the matrix as a scrolling table.** A full hypotheses × evidence table doesn't fit a phone. Columns are letters, cells are glyphs, and the matrix highlights which rows separate the explanations. That last part matters more than the grid.
7. **A drag-only slider dial.** Rejected for the platform reason (no drag outside scroll views) and on its merits. Segments plus steppers plus presets are faster, more precise and accessible.
8. **Onboarding carousels, streaks and badges.** Rejected. One first-run screen. The fun is in the dials, not in points.
9. **Shared break leaderboards.** Tempting, but a ranking of "who broke the most claims" would reward exactly the bad-faith pushing that the edge zones exist to label. Show counts per claim, never per person.
10. **A pale, atlas-style globe in muted ocean and sand.** The first version of this direction drew the globe as a stand-in atlas page, and its text read as if that were the design. It is not. The globe must be as realistic as we can make it, so the paper panels sit over a photoreal Earth and the tokens, elevation rule and overlays are designed for that.
11. **Things I'd cut if time is short**: the Shadow clock and Walk & time instruments, the share-sheet mirror of the extension, and night theme on desktop. Keep the dials, the matrix and the unknowns: they are the product.

## Native constraints checklist

- No gradients, shadows, blurs, backdrop filters, masks or clip paths anywhere in the app tree. Elevation is a border. The one exception is the globe: it is a separate GPU view behind the app tree and may use shading and imagery. The app tree is transparent over it.
- One radius per box. No per-edge borders: dividers are 1 px boxes.
- System font, no letter-spacing, no truncation control. Every string wraps, and every row grows.
- Flexbox only, absolute positioning with insets, no fixed or sticky, no z-index: tree order layers the globe, then the sheet, then toasts.
- Transforms only for the decorative swing. Bob geometry is computed per angle. Nothing depends on a transform for layout.
- Every control works by tap: segments, steppers, presets, the detent handle and pills. Drag is a web or scroll-view enhancement only.
- The prototype obeys these rules inside `#app`. The globe stand-in sits outside it, in its own canvas. The review bar at the top is prototype chrome and does not.
