import { type ClassValue, clsx } from "clsx";
import { extendTailwindMerge } from "tailwind-merge";

const mergeClasses = extendTailwindMerge({
  extend: { theme: { text: ["ui-label", "ui-meta"] } },
});

export function cn(...inputs: ClassValue[]) {
  return mergeClasses(clsx(inputs));
}

export type WithElementRef<T, U extends HTMLElement = HTMLElement> = T & {
  ref?: U | null;
};

export type WithoutChildren<T> = T extends { children?: any } ? Omit<T, "children"> : T;

export type WithoutChild<T> = T extends { child?: any } ? Omit<T, "child"> : T;

export type WithoutChildrenOrChild<T> = T extends { children?: any; child?: any }
  ? Omit<T, "children" | "child">
  : T extends { children?: any }
    ? Omit<T, "children">
    : T extends { child?: any }
      ? Omit<T, "child">
      : T;
