/**
 * Writes `text` to the clipboard and flips `setCopied(true)` for `resetMs`
 * before resetting it — the copy-button feedback shared by every "Copy"
 * button in the pack builder.
 */
export async function copyWithFeedback(
  text: string,
  setCopied: (copied: boolean) => void,
  resetMs = 1500,
): Promise<{ ok: true } | { ok: false; error: unknown }> {
  try {
    await navigator.clipboard.writeText(text);
    setCopied(true);
    setTimeout(() => setCopied(false), resetMs);
    return { ok: true };
  } catch (error) {
    return { ok: false, error };
  }
}
