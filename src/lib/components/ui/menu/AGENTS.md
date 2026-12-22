# Menu primitive

`src/lib/components/ui/menu/` — hand‑rolled, Svelte 5 / runes, no `bits-ui`. Provides `Menu.Root` + `Menu.Trigger` + `Menu.Content` + `Menu.Item` (see `index.ts`).

Contract (read before changing any file in this folder):

- **`Menu.Trigger` MUST register its element with the context** via `ctx.setTriggerEl(ref)` inside an `$effect`, and clear it on teardown. Without this, `Menu.Content`'s positioning derived (`ctx.triggerEl.getBoundingClientRect()`) never sees a non‑null trigger and the popup is hidden (`{#if ctx.open && position}` stays `false`). This was the original regression that made the Library "Wszystkie źródła" dropdown do nothing on click.
- **`Menu.Root.setOpen` MUST update `ctx.open` in addition to the bound `openProp`** — `ctx.open` is a one‑shot snapshot of `openProp` at construction (Svelte 5 `$state` object literal), so a `setOpen` that only writes back to `openProp` leaves `ctx.open` permanently `false`. Every read of `ctx.open` from `Menu.Trigger` (`aria-expanded`, chevron rotation), `Menu.Content` (`{#if ctx.open && position}`) and `Menu.Item` would stay `false` and the popup would never render.
- **`Menu.Content` MUST be portaled to `document.body`** via `use:portal` (see `src/lib/actions/portal.ts`). Otherwise any ancestor with `transform`, `filter`, `backdrop-filter`, `perspective`, `contain: paint` or `will-change: transform` becomes the fixed‑position containing block — the Library toolbar's `backdrop-blur` was the original culprit, shifting the popup to the right of the trigger. With the portal the popup anchors to the viewport: `position: fixed; top: rect.bottom + 4px; left: rect.left`. Do not reintroduce `top: auto; bottom: 4px` — it pins the popup to the bottom of the viewport.
- **`Menu.Item` MUST close the menu before invoking the parent `onclick`** — the prop spread `{...rest}` comes after the explicit `onclick={select}` on the root `<div>` and would otherwise override it. The `onclick` prop is therefore destructured out of `...rest` and forwarded explicitly from inside `select()`. Keyboard activation (`Enter`/`Space`) calls the same `select(e)` path.
- **`Menu.Item` default layout (no children snippet)** is a horizontal row: `label` on the left (bold when `selected`), a `flex-1` spacer, optional `description` (small mono), then a `Check` icon on the far right (only when `selected`). Consumers that pass a children snippet bypass this layout and are responsible for their own markup. The library source filter uses the label-only path; callers needing a description should pass it as the `description` prop, not as inline children.
- The root `onSelect` callback is fired via `ctx.onSelectCallback` (see `Menu.Item.select`); do not call it from `Menu.Content`.
- The `align` prop on `Menu.Content` is intentionally not implemented (positions are derived from the trigger rect only); keep it out of `...rest` so unused‑vars lint stays clean.

Used by `src/routes/library/+layout.svelte` for the "Wszystkie źródła" source filter and by the overflow menu in `src/routes/session/+page.svelte`. Any new consumer of the `Menu` primitive must follow the same contract — if a regression reappears here, the Library source filter is the fastest manual repro.

## Manual regression check

1. `bun run dev` and open `/library`.
2. Click "Wszystkie źródła" — the dropdown must open directly under the trigger and list every configured repository plus the "Wszystkie źródła" entry, with the current selection check‑marked.
3. Pick a repository — the dropdown must close, the trigger label must update, and the active tab's store (`discoverStore` or `myLibraryStore`) must have exactly that repository id in `repositoryIds` (filter is applied via the layout `$effect` that calls that store's `resetAndQuery()`).
4. Click outside the open menu — it must close without selecting.
5. Press `Escape` while open — same, and focus returns to the trigger.

## Automated regression check

`tests/frontend/library-layout.test.ts` renders the actual library layout and source menu, supplies browser geometry and verifies opening, selecting a source, closing and updating the library filter. Run `bun run test:coverage`. Keep trigger registration, portal behavior and selection ordering observable through DOM interactions.
