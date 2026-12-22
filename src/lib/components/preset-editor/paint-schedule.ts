/**
 * Runs `paint` on the next animation frame (or a zero timeout where there is
 * none, e.g. in tests) and returns its cancel function. Overlays repaint at
 * most once per screen refresh while a slider or pointer changes far faster.
 */
export function schedulePaint(paint: () => void): () => void {
  if (typeof requestAnimationFrame === "function") {
    const id = requestAnimationFrame(paint);
    return () => cancelAnimationFrame(id);
  }
  const id = setTimeout(paint, 0);
  return () => clearTimeout(id);
}

/**
 * Shortest gap between two paints of one overlay (about 15 per second). A
 * full-ROI mask over a 1440p frame costs 10-15 ms; repainting it on every
 * animation frame while a slider is dragged kept a core busy for nothing the
 * eye could follow.
 */
export const MIN_PAINT_INTERVAL_MS = 66;

/** One overlay's repaint gate; see {@link createPainter}. */
export type Painter = {
  /**
   * Schedules `paint` unless `objects` (compared by identity, e.g. the canvas
   * and the frame buffer) and `key` match the last paint. Returns the cancel
   * function, so it can be returned from a Svelte `$effect`.
   */
  request(objects: readonly object[], key: string, paint: () => void): () => void;
};

/**
 * Repaint gate for one overlay canvas. Inputs identical to the last paint
 * (same objects, same serialized key) are skipped, and paints are spaced
 * at least `minIntervalMs` apart. The newest request always paints in the end,
 * so the overlay settles on the value the slider was released at.
 */
export function createPainter(minIntervalMs = MIN_PAINT_INTERVAL_MS): Painter {
  let lastObjects: readonly object[] = [];
  let lastKey: string | null = null;
  let lastAt = Number.NEGATIVE_INFINITY;
  return {
    request(objects, key, paint) {
      const same =
        key === lastKey &&
        objects.length === lastObjects.length &&
        objects.every((object, i) => object === lastObjects[i]);
      if (same) return () => {};
      const wait = Math.max(0, lastAt + minIntervalMs - Date.now());
      let cancelFrame: (() => void) | null = null;
      const run = () => {
        cancelFrame = schedulePaint(() => {
          lastObjects = objects;
          lastKey = key;
          lastAt = Date.now();
          paint();
        });
      };
      if (wait === 0) {
        run();
        return () => cancelFrame?.();
      }
      const timer = setTimeout(run, wait);
      return () => {
        clearTimeout(timer);
        cancelFrame?.();
      };
    },
  };
}

/** Stable identity of everything a mask or highlight paint depends on. */
export function paintKey(...parts: unknown[]): string {
  return JSON.stringify(parts);
}

/** The 2D context of `canvas` when it can create and put image data. */
export function imageContext(canvas: HTMLCanvasElement): CanvasRenderingContext2D | null {
  const context = canvas.getContext("2d");
  if (
    !context ||
    typeof context.createImageData !== "function" ||
    typeof context.putImageData !== "function"
  ) {
    return null;
  }
  return context;
}
