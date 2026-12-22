import { appUpdateStore } from "$lib/stores/app-update.svelte";
import { sessionStore } from "$lib/stores/session.svelte";
import { unsavedWork } from "$lib/stores/unsaved-work.svelte";
import { describeUpdate, type UpdateView } from "./describe-update";

/** What every update surface shows now; null until the status is loaded. Reactive in `$derived`. */
export function currentUpdateView(): UpdateView | null {
  const { status } = appUpdateStore;
  return (
    status &&
    describeUpdate(status, {
      sessionActive: sessionStore.active,
      unsavedWork: unsavedWork.exists,
    })
  );
}
