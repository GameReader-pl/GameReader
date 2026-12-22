// Zoom and pan of the screenshot. Every canvas layer is positioned from one
// `FitRect`, so moving that rectangle moves the picture, the areas, the colour
// sampler and the mask together.

import type { RoiRect } from "#lib/bindings.ts";
import { clamp01, type FitRect } from "./roi-geometry";

export const MAX_ZOOM = 8;
/** Room kept around the picture for the corner handles of an area. */
export const HANDLE_ROOM = 10;
const BUTTON_FACTOR = 1.5;
/** How much of the canvas an area fills when it is shown up close. */
const CLOSE_UP = 0.85;

type Size = { width: number; height: number };
type Point = { x: number; y: number };

function placeAxis(center: number, length: number, room: number): number {
  if (length + 2 * HANDLE_ROOM <= room) return (room - length) / 2;
  const start = room / 2 - center * length;
  return Math.min(HANDLE_ROOM, Math.max(room - HANDLE_ROOM - length, start));
}

export class CanvasZoom {
  /** 1 shows the whole screenshot. */
  zoom = $state(1);
  /** The picture point in the middle of the canvas, as shares of the picture. */
  #center = $state.raw<Point>({ x: 0.5, y: 0.5 });
  /** The canvas and the picture at zoom 1, reported by the canvas. */
  #canvas = $state.raw<{ base: FitRect; size: Size } | null>(null);

  get zoomed(): boolean {
    return this.zoom > 1;
  }

  measure(base: FitRect | null, size: Size): void {
    this.#canvas = base && { base, size };
  }

  /** Where the picture lies on the canvas. */
  place(base: FitRect, size: Size): FitRect {
    if (!this.zoomed) return base;
    const width = base.width * this.zoom;
    const height = base.height * this.zoom;
    return {
      left: placeAxis(this.#center.x, width, size.width),
      top: placeAxis(this.#center.y, height, size.height),
      width,
      height,
    };
  }

  #set(zoom: number, center: Point): void {
    this.zoom = Math.min(MAX_ZOOM, Math.max(1, zoom));
    this.#center = { x: clamp01(center.x), y: clamp01(center.y) };
    if (!this.#canvas) return;
    // Keep the centre that is really shown, so panning back from an edge
    // answers at once.
    const { base, size } = this.#canvas;
    const fit = this.place(base, size);
    this.#center = {
      x: (size.width / 2 - fit.left) / fit.width,
      y: (size.height / 2 - fit.top) / fit.height,
    };
  }

  in(): void {
    this.#set(this.zoom * BUTTON_FACTOR, this.#center);
  }

  out(): void {
    this.#set(this.zoom / BUTTON_FACTOR, this.#center);
  }

  reset(): void {
    this.#set(1, { x: 0.5, y: 0.5 });
  }

  /** Zooms and keeps the picture point under `at` (canvas pixels) in place. */
  zoomAt(at: Point, factor: number): void {
    if (!this.#canvas) return;
    const { base, size } = this.#canvas;
    const fit = this.place(base, size);
    const zoom = Math.min(MAX_ZOOM, Math.max(1, this.zoom * factor));
    const width = base.width * zoom;
    const height = base.height * zoom;
    this.#set(zoom, {
      x: (at.x - fit.left) / fit.width + (size.width / 2 - at.x) / width,
      y: (at.y - fit.top) / fit.height + (size.height / 2 - at.y) / height,
    });
  }

  /** Moves the picture by canvas pixels. */
  pan(dx: number, dy: number): void {
    if (!this.#canvas || !this.zoomed) return;
    const { base } = this.#canvas;
    this.#set(this.zoom, {
      x: this.#center.x - dx / (base.width * this.zoom),
      y: this.#center.y - dy / (base.height * this.zoom),
    });
  }

  /** Shows an area, given in shares of the picture, as large as it fits. */
  showRect(rect: RoiRect): void {
    if (!this.#canvas) return;
    const { base, size } = this.#canvas;
    const width = Math.max(rect.width ?? 0, 0.01);
    const height = Math.max(rect.height ?? 0, 0.01);
    this.#set(
      CLOSE_UP * Math.min(size.width / (width * base.width), size.height / (height * base.height)),
      { x: (rect.x ?? 0) + width / 2, y: (rect.y ?? 0) + height / 2 },
    );
  }
}
