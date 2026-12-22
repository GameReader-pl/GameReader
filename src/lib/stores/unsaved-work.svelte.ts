import { untrack } from "svelte";

/**
 * Editors holding changes that would be lost if the app closed.
 *
 * Leaving a page is guarded by the page itself; this is for actions that end
 * the whole process, such as installing an update.
 */
class UnsavedWork {
  #editors = $state(0);

  /** Whether any editor has unsaved changes. */
  get exists(): boolean {
    return this.#editors > 0;
  }

  /** Registers an editor until the returned function runs. Made for `$effect`. */
  hold(): () => void {
    this.#add(1);
    return () => this.#add(-1);
  }

  // Untracked: the effect that registers must not depend on the count.
  #add(delta: number): void {
    untrack(() => (this.#editors += delta));
  }
}

export const unsavedWork = new UnsavedWork();
