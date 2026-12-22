# Frontend tests

`frontend/utilities.test.ts` covers shared index generation's UTC `published_at`
default for blank fields and preservation of explicit timestamps.

Library tests cover newest-first/alphabetical query parameters, toolbar selection
with active filters, and obsolete sort responses. Badge tests cover the three
latest publications regardless of age, ranking independent of filters/sort/pages,
missing/invalid/future dates, source identities, local imports, and coexistence
with installed and update indicators. Both card variants keep `Zainstalowano`
visible without hovering only when `showInstalledBadge` is enabled, follow
installed-state changes, and mark local imports. Actual route tests verify that
Discover enables the badge and My Library omits it without hiding new/update badges.
Discover route tests also distinguish no matches, an empty catalog and a failed
request, and cover clearing filters and retrying. Toolbar tests pin a single
unfiltered request when a pending search is cleared. System and Sound page tests
use the visible names of the switches and sliders to cover their accessible
label associations. Session route tests mock the artifact download progress
event alongside other native subscriptions.
Session log regressions cover filtering Napisy in place from the header popup,
the played / total tab count across filters, playback details from transcript
and legacy pump timing records, keyboard tab navigation, following a fixed-size rolling
tail, and read and file action failures. Session lifecycle tests cover stale
log responses and reopening the latest session in a recreated webview. Route
tests exercise the read-only history view and restoration of keyboard focus
when returning to setup.
Library tests exercise the virtual grid against the main scroll host, automatic
paging, a failed page with explicit retry, stale filters and empty continuation
pages. Toolbar tests cover the refresh action and the shared repository cooldown.
Sesja tests open the sidebar import dialog, complete a mocked ZIP import and
confirm that the installed rail reloads. They also verify that an update action
sits beside Start and that Session resolves a freshly downloaded catalog entry
to the correct installed pack. The rail test checks Polish alphabetical order,
keyboard selection of installation order and preservation of the active pack.
Pack settings layout tests verify the shared sidebar and return to the same pack.
Library details expose one action and allow
opening an installed pack even when the platform cannot use one of its sources.
Publication ordering before pagination
is also exercised against the real in-memory database in gr-db's repository tests.

Run `bun run test` for a single Vitest run, `bun run test:watch` while developing,
and `bun run test:coverage` for the enforced coverage gate. These commands run
SvelteKit sync first so a fresh checkout has route types and aliases.

`tests/frontend/` contains unit, rune-store, component and route integration
tests. Vitest uses the real Svelte compiler, Svelte Testing Library and jsdom.
Mock native Tauri commands/events, file dialogs and browser capabilities at their
boundaries; keep application stores and components real when testing their
integration. Do not transpile source strings or replace Svelte runes with fake
globals. The legacy store adapter only isolates module instances and installs
native-boundary spies for the ported regression tests.

Prefer accessible roles and labels, user interactions and observable behavior.
Cover failures, cancellation, stale responses, cleanup and pending operations
as well as success. Deferred promises exercise races without arbitrary sleeps;
fake timers exercise debounce and timeout boundaries. Dispose subscriptions,
restore global stubs and unmount components. Browser geometry, image decoding and
native APIs require explicit test doubles because jsdom does not implement them.

Coverage includes all production `.ts`, `.js` and `.svelte` files under `src/`,
including files never imported by a test. Only generated Tauri bindings,
declarations and test files are excluded. Keep the global minimum at **80% for
statements, branches, functions and lines**. Do not exclude application code or
add coverage-ignore comments to meet the gate. Add regression tests instead.

Frontend and full PRs run `.github/workflows/frontend-quality.yml` as independent
`static`, `test` and `build` jobs. Static runs format, lint and type-check.
The single `test` job runs the whole suite with
`--pool=vmThreads --maxWorkers=2` on the 2-vCPU runner; Vitest's default there
is one worker, which leaves half the runner idle. `vmThreads` runs every test
file in a fresh VM context with a fresh window and module graph, preserving
module-mock and DOM isolation: the jsdom module is loaded once per worker, while
each file creates and closes its own JSDOM instance. Do not replace it with
`isolate: false`: files must not share a window or module state. Because each file
runs in its own realm, production code must not depend on realm identity:
`structuredClone` returns host-realm arrays that Svelte `$state` will not
proxy (copy reactive data with `$state.snapshot`), and `instanceof Element`
fails for DOM nodes (check by shape, e.g. `"closest" in target`). Global
lookups such as `Math.*` are also far slower in a VM context, so an exhaustive
pure-math sweep belongs in a bounded, targeted loop, not millions of calls.
A test that passes in the default pool can fail only on CI; reproduce with
`bun run test:coverage -- --pool=vmThreads --maxWorkers=2`. The job enforces the unchanged global 80%
statements/branches/functions/lines gate over the same production
include/exclude set and uploads reports for 14 days. The production build runs in
its own job with no test dependency. Each job reports its own status; there is
no aggregate wrapper job. Keep test files isolated; do not enable concurrent
tests within a shared jsdom file. Locally,
`coverage/index.html` provides the annotated report; `coverage/lcov.info` and
JSON reports support tooling. `vite.config.js` excludes the entire coverage
directory from the dev watcher, including its deletion and recreation.

The test job restores `node_modules/.vitest-cache` through `actions/cache`.
Vitest content-addresses each transformed module and includes its config in the
cache key, so source edits miss only affected entries; the workflow key also
hashes `bun.lock` and the transform configs. The save key includes the PR merge
commit because GitHub caches are immutable: each revision persists its fresh
transforms, while the restore prefix reuses the newest cache with a compatible
config. Files that import only plain `.ts` modules opt into the `node`
environment with a top-level `// @vitest-environment node` docblock. Everything
that renders Svelte, touches the DOM, or imports a `.svelte.ts` rune module stays
in jsdom: Svelte compiles rune modules differently for SSR, which changes the
instrumented coverage denominator. Keep the jsdom environment and default
isolation for those files.

Import Lucide icons through `@lucide/svelte/icons/<name>`, never the
`@lucide/svelte` barrel. The barrel re-exports about 1,760 Svelte modules.
Because Vitest isolates every test file, one barrel import from any component
made the whole icon graph part of each file's module graph; that was 142,533
module evaluations and 45% of a warm run before the subpath conversion. Subpath
imports load only the icons a component uses and keep the coverage denominator
identical.

The preset editor page tests follow the canvas-first flow: a screenshot, the area, settings sections, reading, the test and saving, with repair links that open and focus a section and a test marked outdated after an edit. They also cover undo and redo, the question before unsaved changes are lost, tips that start folded and remember being opened, full screen with a live sampler, and screenshot import (multi-select, cancellation, failure, adding more). The state tests pin stale OCR and stale test results. Canvas tests cover move versus draw, selecting areas, zoom and pan. Inspector tests open one `section` at a time and then its advanced section to exercise exact edits. `RoiCanvas` keeps 10 px around the image, so canvas tests mock a 1020×520 box at -10,-10 to place a 1000×500 image at 0,0.

These tests verify frontend behavior with native boundaries simulated. Native
WebView behavior, actual file dialogs, game capture, OCR models and audio playback
still require the component-specific manual smoke checks. They are not exercised
by the jsdom coverage percentage.

`frontend/signal-sampling.test.ts`, `frontend/signal-color.test.ts` and
`frontend/pixel-sampling.test.ts` pin the
preset editor's in-app signal colour chooser and screenshot sampler: keyboard
palette selection, focus restoration, custom RGB (`r/g/b`) commit/validation,
the live colour readout and loupe, 3×3 median sampling, multi-point colour and
tolerance, the ROI-limited match highlight, exact
source-pixel RGB on a scaled fitted preview, pointer-leave/letterbox cursor
preservation for arrow-key sampling, letterbox rejection, visible decode
failures, token/target invalidation and one live sampler in full
screen. Canvas 2D and image decoding need explicit doubles in jsdom; the
real webview path stays in the preset-editor manual smoke checklist.

`frontend/signal-mask.test.ts` runs `crates/gr-ocr/tests/fixtures/signal_mask_vectors.json`
(imported as JSON) against the editor's TS mask mirror; the Rust gate runs the
same file in `crates/gr-ocr/tests/signal_mask_vectors.rs`. Add a case to the
JSON when the mask's semantics change, so both sides are checked. A case may
carry `width` for 2-D pixels (outline rules read neighbours); the colour models
(R/G/B, HSV), outline rules and mask variants each have cases there (a
case may also carry `expected.variants`, term counts per variant, checked
when present). `frontend/mask-variants.test.ts` covers the variant helpers
(colour names, seeding, signal removal, validation, legacy floor), the
`no_variant` reject wording and the per-term floor suggestion.
`frontend/signal-matcher.test.ts` pins the compiled per-pixel matchers to
`signalMatches` / `isOutline` (over every vector signal and a colour lattice)
and the overlay painter's skip/space/latest-wins behaviour.
`frontend/color-model.test.ts` and `frontend/signal-fit.test.ts` cover the TS
colour-test mirror, the legacy tolerance and multi-point fits per model;
`frontend/signal-model-control.test.ts` covers the model/outline controls,
including the value and highlight following a slider drag before release.
`frontend/signal-detection-model.test.ts` and `frontend/mask-tuning.test.ts`
cover the copy/validation/legacy-floor helpers, the required-signal condition
and reject wording, and the frame-label threshold suggestions.

`frontend/settings-pages.test.ts` checks the concise session-shortcut description,
rebinding through the shared recorder and reset to default `Home`. Native tests
retain active-stop, idle-setup-only and failed-stop window restoration coverage.

The same settings-page suite covers `Pomiń` rebinding, persistence invocation and reset to `End` while preserving `Home`.
It also pins the session-first, Skip-second presentation and SkipForward icon.
Audio-output settings tests preserve full endpoint labels and stable selection IDs.

Platform capability tests use `platform-fixture.ts` (`usePlatform` seeds a cached
Windows/Linux report; `clearPlatform` exercises the loading/error path).
`platform-store.test.ts` covers one-shot caching, concurrent callers, failed
reports keeping every flag closed, and recovery through `reload`. `linux-ui.test.ts`
covers the session page on Windows and Linux, portal start, HOOK-only and
dual-mode packs, persisted HOOK navigation, capability loading/error/retry, and
portal ownership on teardown (idle release, pending/active start retention,
failed-start cleanup, native stop/failed-start release-event invalidation
without touching a different handle, accepted-start setup relinquish followed
by a fresh stop-to-selection flow, setup remount after a stop, release bursts,
and old/new-handle races including duplicate-close avoidance). `session.test.ts`
covers the portal release event, its recovery toast, every released ID being
retained and listener teardown.
`linux-controls.test.ts` covers the library start actions, hook-only pack
management, ducking, the translated overlay limitation copy, pending capability
reads, disabled controls and capability retry. `shortcut-status-store.test.ts`
covers one-shot hydration/listening, full event snapshots, stale-load races,
read failures that preserve the last diagnostic snapshot, listener
failure/recovery through `refresh`, retry command failures and listener teardown
after disposal. `shortcut-status-ui.test.ts` covers active, pending, partial,
failed and unsupported registration, rejected and unprovable portal triggers,
read-error and observation-error recovery without erasing saved bindings,
overlay blockers on the dependent shortcut rows and unchanged Windows behavior.
`shortcut-status-copy.test.ts` covers accelerator/trigger normalization,
unprovable trigger formatting and the Polish reason translations.
`overlay-status-store.test.ts` covers the retained operational overlay snapshot,
stale-response fencing, listener failure/recovery, retry command failures and
disposal. `overlay-runtime-ui.test.ts` covers a retained renderer failure in the
active session monitor, the real overlay-toggle retry, live status events,
monitor-source recovery through the portal picker, and the unavailable path
without an overlay action.
`portal-source-picker.test.ts` covers portal selection, geometry/preview,
cancellation/retry, reselection, late stale responses, and disposal (late handle
released instead of published, stale cleanup leaves a newer selection intact).
`settings-layout-platform.test.ts` keeps the overlay section hidden when the
platform cannot present it. Direct
`/settings/overlay` and `/library/<id>/settings/hook` routes remain reachable and
explain the limitation instead of 404ing.
`onboarding.test.ts` covers scroll-gated legal consent and its persisted key,
the illustrated three-step guide, finish-to-Library routing, initial and
per-step heading focus, first-run Escape behavior, Tab/Shift+Tab containment,
modal ownership blocking the command-palette shortcut, replay that cannot
displace an unfinished first run, and standalone replay restoring its trigger
without touching consent/completion storage. `repositories-page.test.ts` covers
the built-in repository's locked Polish state from the generated
`Repository.built_in` flag, retained refresh, and the unchanged
switch/refresh/remove controls on third-party rows. `repositories.test.ts`
covers typed `{ code: "built_in", message }` mutation rejections in the store
without leaking `[object Object]`, while legacy string and unknown-object
diagnostics keep their previous display.

`frontend/line-appearance.test.ts` covers the line-appearance check: learning
only widens (colour dedup, share, height, background only when enabled), the
backend-mirrored validation, editor/save round trips, the **Filtr wyglądu** section
(toggles, colours, share, height, rotate warning, sampling into the right
list) and the OCR panel's removed-line list and learn actions.
`preset-editor-state.test.ts` pins that loading a preset keeps imported
screenshots and the active frame.

App update tests: `describe-update.test.ts` pins the copy and next action of every step and
error, `app-update-store.test.ts` hydration and one operation at a time, and
`app-update-ui.test.ts` the title bar panel and the settings row. `app-shell.test.ts` guards
that the title bar keeps its controls, and its open panel closes, when the update button goes
away. Use `Popover`'s `portaled` there: a hand-written `use:portal` node must not be the last of
several root nodes of an `{#if}` block. Build statuses with `appUpdateStatus` from
`app-update-fixture.ts`.
