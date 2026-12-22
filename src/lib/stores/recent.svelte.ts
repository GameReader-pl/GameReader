import { writable } from "svelte/store";

export type RecentItem = {
  kind: "voice-pack" | "preset" | "plugin";
  id: string;
  name: string;
  gameId?: string;
  at: number;
};

const MAX = 12;

function load(): RecentItem[] {
  if (typeof localStorage === "undefined") return [];
  try {
    const raw = localStorage.getItem("gamereader:recent");
    if (!raw) return [];
    const parsed = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    return parsed.filter((r): r is RecentItem => typeof r === "object" && !!r);
  } catch {
    return [];
  }
}

function save(items: RecentItem[]) {
  if (typeof localStorage === "undefined") return;
  try {
    localStorage.setItem("gamereader:recent", JSON.stringify(items.slice(0, MAX)));
  } catch {
    // ignore
  }
}

const store = writable<RecentItem[]>(load());

export const recent = {
  subscribe: store.subscribe,
  push(item: Omit<RecentItem, "at">) {
    store.update((list) => {
      const filtered = list.filter((r) => !(r.kind === item.kind && r.id === item.id));
      const next: RecentItem[] = [{ ...item, at: Date.now() }, ...filtered].slice(0, MAX);
      save(next);
      return next;
    });
  },
  clear() {
    store.set([]);
    save([]);
  },
};
