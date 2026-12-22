import { vi } from "vitest";

/** Import the production rune module through Vite; mock only its native boundary.
 * @param {string} modulePath
 * @param {string} exportName
 * @param {Record<string, (...args: any[]) => any>} replacements
 * @param {(store: any) => Promise<void>} run
 */
export async function withStore(modulePath, exportName, replacements, run) {
  vi.resetModules();
  const { commands, events } = await import("#lib/bindings.ts");
  for (const [name, implementation] of Object.entries(replacements)) {
    const boundary = /** @type {Record<string, (...args: any[]) => any>} */ (commands);
    vi.spyOn(boundary, name).mockImplementation(implementation);
  }
  for (const event of Object.values(events)) {
    vi.spyOn(event, "listen").mockResolvedValue(() => {});
  }
  try {
    const module = await import(/* @vite-ignore */ modulePath);
    await run(module[exportName]);
  } finally {
    vi.restoreAllMocks();
  }
}
