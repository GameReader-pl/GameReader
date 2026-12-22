import { render, within } from "@testing-library/svelte";
import Inspector from "#lib/components/preset-editor/editor-inspector.svelte";
import type { SectionId } from "#lib/components/preset-editor/editor-sections.ts";
import type { PresetEditorState } from "#lib/components/preset-editor/preset-editor-state.svelte.ts";

type Props = {
  editor: PresetEditorState;
  section: SectionId | null;
  onSection?: (section: SectionId | null) => void;
  showMask?: boolean;
  onShowMask?: (show: boolean) => void;
  onImageEdit?: () => void;
};

const QUERY = /^(get|query|find)(All)?By/;

/**
 * Renders the inspector, whose sections all sit open side by side, and scopes
 * every query to the column of `section` (the whole inspector when it is
 * `null`). A `rerender` with another section moves the scope with it.
 */
export function renderInspector(props: Props) {
  const view = render(Inspector, props);
  let current = props.section;
  const scope = () => {
    const column = current
      ? view.container.querySelector<HTMLElement>(`[data-section-column="${current}"]`)
      : null;
    return within(column ?? view.container);
  };
  return new Proxy(view, {
    get(target, key, receiver) {
      if (key === "rerender") {
        return (next: Partial<Props>) => {
          if ("section" in next) current = next.section ?? null;
          return target.rerender(next);
        };
      }
      if (typeof key === "string" && QUERY.test(key)) {
        return (...args: unknown[]) =>
          (scope() as unknown as Record<string, (...a: unknown[]) => unknown>)[key](...args);
      }
      return Reflect.get(target, key, receiver);
    },
  });
}
