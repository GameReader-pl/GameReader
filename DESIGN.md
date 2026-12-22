# DESIGN.md — Instrument bench

The pack generator's visual world. Committed direction, replacing the previous
card-and-accent-soft studio. Applies to `src/lib/components/pack-builder/` and
the `/developer/pack-builder` route; the rest of GameReader's chrome is only
borrowed from where noted.

## The idea

The author is running a bench, not browsing a website. A bench is flat, it has
one work surface, its readouts are numbered, and every lamp means exactly one
thing. The screen should read the way the *tool* reads: inputs on the left,
the result of the work on the right, and a status line you can trust from across
the room.

Concretely, three structural consequences:

1. **The instrument panel is at the top.** Pack totals and the eight-stage
   pipeline are a fixed instrument panel, always visible, never scrolled. The
   work surface below scrolls.
2. **Status is a lamp plus a word.** Never a tinted card fill. A `done` stage
   has a filled lamp; a `blocked` stage has a hollow warning-coloured lamp; a
   failed validation has a filled destructive lamp. The word beside it says
   which. Colour alone never carries meaning.
3. **Numbers are monospaced.** Every count, identifier, path, percentage and
   checksum is set in Geist Mono with tabular figures, right-aligned in its
   column. Prose is Geist Sans. Mono is doing measurement, not costume.

## Tokens

All values come from `src/app.css`. Nothing in the studio invents a colour.

> **Palette changed (launcher redesign).** The app-wide palette moved to neutral
> graphite (`--background` `#101113`, `--background-elevated` `#17181b`,
> `--surface` `#1f2024`, `--accent` `oklch(0.6 0.18 285)`); see the Design system
> section of `AGENTS.md`. The values and contrast ratios in the table below
> describe the previous violet-tinted palette and must be re-measured before
> they are relied on. The studio's structure and rules are unchanged.
> Micro-labels are now sentence case with normal tracking (no uppercase), the
> stepper circles are 28 px with a neutral active state (accent only once a
> stage is done), and glyph tiles are neutral surfaces, matching the app.

| Token | Value (dark) | Role |
|---|---|---|
| `--background` | `oklch(0.13 0.02 285)` | The bench ground. |
| `--background-elevated` / `--card` | `oklch(0.165 0.025 285)` | Working surfaces (`.bench-pane`). |
| `--surface` | `oklch(0.19 0.03 285)` | Raised chips, toolbar controls, table headers. |
| `--border` | `oklch(1 0 0 / 8%)` | Hairlines: the primary structural device. |
| `--border-strong` | `oklch(1 0 0 / 14%)` | Control outlines that must be visible (inputs, sliders, dropzone). |
| `--foreground` | `oklch(0.97 0.005 285)` | Values and body. |
| `--foreground-muted` | `oklch(0.72 0.015 285)` | Labels, hints, secondary prose. |
| `--foreground-subtle` | `oklch(0.61 0.02 285)` — **raised in studio scope** | Micro-labels (uppercase mono), placeholder, empty-state glyphs. |
| `--accent` | `oklch(0.603 0.214 285)` | Primary action, active stage, focus ring. |
| `--accent-ink` | `color-mix(in oklch, var(--accent) 78%, var(--foreground))` | Accent *text*; small accent type always uses this, never raw `--accent`. |
| `--accent-soft` | `oklch(0.603 0.214 285 / 12%)` | Active-stage wash, hover wash. |
| `--success` | `oklch(0.78 0.15 160)` | Passed checks, present artefacts. |
| `--warning` | `oklch(0.83 0.15 82)` | Outstanding work, partial results. |
| `--destructive` | `oklch(0.72 0.18 25)` | Blocking errors, deletions, overwrites. |

Text contrast on the bench ground (computed from the token values, ground →
pane): `--foreground` 18.5:1 → 17.7:1, `--foreground-muted` 8.1:1 → 7.8:1,
`--foreground-subtle` 5.3:1 → 5.1:1, `--accent-ink` 6.6:1 → 6.3:1, `--success`
8.7:1 → 8.4:1, `--warning` 9.9:1 → 9.5:1, `--destructive` 5.0:1 → 4.8:1. Every one
clears AA at its size. Raw `--accent` measures 4.8:1 on the ground and 4.6:1 on a
pane — it passes for normal text, but the studio uses `--accent-ink` for **all**
small accent text and reserves raw `--accent` for fills, rings and lamps.

The app's global `--foreground-subtle` is `oklch(0.55 0.02 285)`, which measures
**4.1:1** on the bench ground — under AA for the 9px micro-labels that lean on it
hardest. The studio therefore raises it to `oklch(0.61 0.02 285)` (5.3:1) inside
`.pack-studio`, rather than shipping micro-labels that a contrast audit fails.

### Radii, space, motion

- Radii: **3px** controls (buttons, inputs, chips, lamps) · **5px** surfaces
  (alerts, dropzone, metric strip, choice rows) · **7px** panes (`.bench-pane`).
  No pills anywhere. No `border-radius: 999px` except true tracks/switch thumbs.
- Space: one 4px sub-grid inside a 8px rhythm. Panel padding 12px, pane-body
  14px/12px, section gap 18px, body padding 22px/20px. Data rows 44px (subtitles)
  and 40px (clips) — both pinned by tests and both correct for the content.
- Motion: `--duration-fast: 120ms` for state, `--duration: 200ms` for panes and
  the meter fill, `--ease-out-quart` for anything that animates in. Nothing
  animates on page entry. `prefers-reduced-motion` kills all of it.

## Type

One family, two cuts. Geist Variable for prose and controls; Geist Mono Variable
for every measured value.

| Role | Size / weight / tracking | Class |
|---|---|---|
| Stage title | 23px / 620 / −0.035em | `.bench-stage-head h2` |
| Stage description | 13px / 400 / 0, max 46ch | `.bench-stage-head .bench-desc` |
| Pane title | 12px / 600 / −0.005em | `.bench-pane-head h3` |
| Section title | 12px / 620 / 0.01em | `.bench-sect-head h3` |
| Body / control | 12px / 400–550 | — |
| Micro-label | 9px mono / 500 / 0.14em uppercase | `.bench-readout dt`, `th`, `.metric .k` |
| Value | 11–16px mono / 500 / tabular | `.bench-readout dd`, `.metric .v`, `.ro dd` |

The 9px micro-labels are uppercase and letterspaced, which is why they hold at
that size; they are never used for anything but a label over or beside a value.

## Structure

```
studio                      flex column, height 100%
├── studio-topbar           fixed. brand · editable path chip · readouts (app chrome, not in the pen canvas)
├── studio-steps            fixed. eight numbered circles connected by a progress line, label under each
├── studio-body             THE ONLY SCROLLER
│   └── studio-stage-head   title + description + status chips
│       └── content         panes / sections / tables
├── studio-readiness        fixed. the one place a blocker or "optional" note is named
└── studio-footer           fixed. back · next-stage context · primary CTA
```

- **Pipeline nodes** are a numbered stepper, matching the live pencil canvas
  (`pencil-new.pen`), not a chip list: each stage is a 36px circle (number, or
  a checkmark once done) with its label centered below, joined by a 2px
  connector whose colour tracks progress (solid once the step it leaves is
  done, half-strength while that step is active, a hairline otherwise). There
  is no phase grouping (no "Zawartość / Prezentacja / Publikacja" row) — the
  canvas doesn't have one. This is one of the few deliberate exceptions to
  "no pill radii": the step circles and their connector dots are round by
  design intent in the source canvas.
- **Stage layout** follows the canvas per stage, not a house style: most
  stages (Napisy, Audio, Ustawienia) are a tools-rail + main-pane `.studio-editor`
  or a `.studio-split` two-column layout; Projekt, Manifest and Budowa are a
  single full-width column of stacked `.studio-panel`s — the canvas has no
  aside/preview panel on those three, so the implementation shouldn't invent
  one either.
- **Commit bar** always shows, left to right: Wstecz · next-stage context (or
  the build CTA on the last stage) · the primary CTA. The readiness strip
  above it is the one place a blocker or "this stage is optional" note is
  named, and it changes tone with its meaning.

Source of truth: when this document and the live pen.dev canvas disagree,
re-read the canvas — this file is a snapshot of it, not the other way round.

### Surfaces

- `.bench-pane` — the working surface: border, `--r-pane`, elevated fill. Used
  for lists, editors, the cropper, and result blocks.
- `.bench-sect` — a labelled block **on** the ground: no fill, a `--border`
  rule under the heading. Used for form groups and settings groups.
- Nested cards are forbidden. A pane may contain sections; a section never
  contains a pane.

### Data

Tables use `<table>` with a sticky mono `thead`. Identifier columns are mono and
muted, text columns are sans and full-contrast. Row actions are icon buttons that
appear at the row's trailing edge; destructive ones turn destructive on hover
only. Readout lists (`.bench-ro`) are a two-column grid: label left, mono value
right, hairline between rows.

## State vocabulary

| Meaning | Lamp | Word | Tone |
|---|---|---|---|
| Stage complete | filled `--success` | — | — |
| Stage active | filled `--accent` + 2px ring | — | `accent` |
| Artefact optional, present | filled `--foreground-muted` | „gotowe" | `accent` |
| Work outstanding | hollow `--warning` | count + noun | `warn` |
| In-flight | spinner | „… w toku…" | `accent` |
| Failed / blocking | filled `--destructive` | what failed | `bad` |
| Not reached | dotted outline | „Ukończ poprzednie etapy" | — |

Alerts (`.bench-alert`) are a hairline box with a **2px** left rule in the tone
colour and the tone mixed into the text — never a fully tinted card. Empty states
name the reason and offer the one action that resolves it.

## Hard rules

- No left sidebar in the pack generator, ever. The pipeline is the navigation.
- No tinted card fills for status; lamps and words only.
- No raw `--accent` for text.
- No gradient text, no glass, no decorative blur. The pipeline's step circles
  and connector dots are the one deliberate exception to "no pill radii" —
  the source canvas draws them round; nothing else in the studio should be.
- No card inside a card.
- Every disabled control's reason is rendered somewhere on the same screen.
- The stage order is fixed and is the same in the pipeline, the commit bar and
  the tests.
