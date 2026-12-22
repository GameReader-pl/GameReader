import { writable, type Writable } from "svelte/store";

export const commandPaletteOpen = writable<boolean>(false);

export const modalOpenCount: Writable<number> = writable<number>(0);

export function bumpModal(delta: number): void {
  modalOpenCount.update((n) => Math.max(0, n + delta));
}
