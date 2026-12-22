import { writable } from "svelte/store";

export type ToastVariant = "info" | "success" | "warning" | "destructive";

export type Toast = {
  id: string;
  title: string;
  description?: string;
  variant: ToastVariant;
  duration: number;
};

const store = writable<Toast[]>([]);

export const toasts = {
  subscribe: store.subscribe,
  push(t: Omit<Toast, "id" | "duration"> & { duration?: number }) {
    const id = Math.random().toString(36).slice(2, 9);
    const toast: Toast = {
      id,
      duration: t.duration ?? 4000,
      title: t.title,
      description: t.description,
      variant: t.variant,
    };
    store.update((list) => [...list, toast]);
    if (toast.duration > 0) {
      setTimeout(() => toasts.dismiss(id), toast.duration);
    }
    return id;
  },
  dismiss(id: string) {
    store.update((list) => list.filter((t) => t.id !== id));
  },
  clear() {
    store.set([]);
  },
};

export function info(title: string, description?: string) {
  return toasts.push({ title, description, variant: "info" });
}
export function success(title: string, description?: string) {
  return toasts.push({ title, description, variant: "success" });
}
export function warning(title: string, description?: string) {
  return toasts.push({ title, description, variant: "warning" });
}
export function destructive(title: string, description?: string) {
  return toasts.push({ title, description, variant: "destructive" });
}
