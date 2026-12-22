// Undo and redo for the areas being edited. Switching a section off, deleting
// an area or loading a preset replaces settings that took several steps to set.

import type { EditorRoi } from "./editor-roi";

export type RoiSnapshot = { rois: EditorRoi[]; activeRoiIdx: number };

const LIMIT = 100;
/** Changes closer together than this are one gesture: typing, a drag. */
const GESTURE_MS = 500;

const keyOf = (snapshot: RoiSnapshot) => JSON.stringify(snapshot.rois);

export class RoiHistory {
  #past = $state.raw<RoiSnapshot[]>([]);
  #future = $state.raw<RoiSnapshot[]>([]);
  #present: RoiSnapshot | null = null;
  #changedAt = -Infinity;

  get canUndo(): boolean {
    return this.#past.length > 0;
  }

  get canRedo(): boolean {
    return this.#future.length > 0;
  }

  /** Forgets everything; `present` becomes the state undo stops at. */
  reset(present: RoiSnapshot): void {
    this.#past = [];
    this.#future = [];
    this.#present = present;
    this.#changedAt = -Infinity;
  }

  record(next: RoiSnapshot, now = performance.now()): void {
    const present = this.#present;
    if (!present) {
      this.#present = next;
      return;
    }
    if (keyOf(present) !== keyOf(next)) {
      if (now - this.#changedAt >= GESTURE_MS || this.#past.length === 0) {
        this.#past = [...this.#past, present].slice(-LIMIT);
      }
      this.#changedAt = now;
      this.#future = [];
    }
    this.#present = next;
  }

  undo(): RoiSnapshot | null {
    const target = this.#past.at(-1);
    if (!target || !this.#present) return null;
    this.#past = this.#past.slice(0, -1);
    this.#future = [this.#present, ...this.#future];
    return this.#restore(target);
  }

  redo(): RoiSnapshot | null {
    const [target, ...rest] = this.#future;
    if (!target || !this.#present) return null;
    this.#future = rest;
    this.#past = [...this.#past, this.#present];
    return this.#restore(target);
  }

  #restore(target: RoiSnapshot): RoiSnapshot {
    this.#present = target;
    // The next change starts its own gesture.
    this.#changedAt = -Infinity;
    return target;
  }
}
