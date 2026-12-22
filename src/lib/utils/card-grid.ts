/** Widest a pack card may be squeezed to before dropping a column. */
const MIN_CARD_WIDTH_PX = 240;

/** Most columns the pack grids ever render. */
export const MAX_CARD_COLUMNS = 4;

/**
 * Column count for a pack-card grid of `width` CSS pixels.
 *
 * `uiScalePercent` matters because the app's zoom setting scales the rendered
 * card, not the measured container: at 150% a 960px container fits the same
 * cards a 640px one does at 100%, so the raw width has to be divided back out
 * before it means anything in card units.
 */
export function columnsForWidth(width: number, uiScalePercent = 100): number {
  const effectiveWidth = width / (uiScalePercent / 100);
  for (let columns = MAX_CARD_COLUMNS; columns > 1; columns--) {
    if (effectiveWidth >= MIN_CARD_WIDTH_PX * columns) return columns;
  }
  return 1;
}

/**
 * Tailwind class for an `n`-column grid.
 *
 * Interpolating the count into the class name (`grid-cols-{n}`) does not work
 * reliably: Tailwind scans source text for complete class names, so such a grid
 * only renders because those classes happen to be spelled out in some other
 * file. Listing them here keeps the grid working on its own merits.
 */
export function gridColumnsClass(columns: number): string {
  switch (columns) {
    case 4:
      return "grid-cols-4";
    case 3:
      return "grid-cols-3";
    case 2:
      return "grid-cols-2";
    default:
      return "grid-cols-1";
  }
}
