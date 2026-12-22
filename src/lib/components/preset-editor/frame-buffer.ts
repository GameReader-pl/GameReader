import type { FrameBuffer } from "./pixel-sampling";

// One decoded frame is kept: the tolerance highlight re-reads the same active
// frame on every hover, and a full-resolution RGBA copy is large (≈8 MB at
// 1080p), so a deeper cache would only hold memory for frames nobody shows.
let cached: {
  src: string;
  width: number;
  height: number;
  promise: Promise<FrameBuffer | null>;
} | null = null;

/**
 * Decodes `src` into raw RGBA bytes. Resolves to `null` when decoding fails,
 * Canvas 2D is unavailable, or the decoded size disagrees with the editor's
 * `width × height` — callers treat that as "no live highlight", never as an
 * error, because the highlight is only an aid.
 */
export function loadFrameBuffer(
  src: string,
  width: number,
  height: number,
): Promise<FrameBuffer | null> {
  // Compare fields instead of building a key: `src` is a multi-megabyte data
  // URL, and the active frame's string is usually the very same reference.
  if (cached && cached.src === src && cached.width === width && cached.height === height) {
    return cached.promise;
  }
  const promise = decode(src, width, height);
  cached = { src, width, height, promise };
  return promise;
}

/** Drops the cached frame (used when the editor's frames go away). */
export function clearFrameBufferCache(): void {
  cached = null;
}

function decode(src: string, width: number, height: number): Promise<FrameBuffer | null> {
  return new Promise((resolve) => {
    const image = new Image();
    image.onload = () => {
      try {
        const naturalWidth = image.naturalWidth || image.width;
        const naturalHeight = image.naturalHeight || image.height;
        if (naturalWidth !== width || naturalHeight !== height) {
          resolve(null);
          return;
        }
        const canvas = document.createElement("canvas");
        canvas.width = width;
        canvas.height = height;
        const context = canvas.getContext("2d", { willReadFrequently: true });
        if (!context) {
          resolve(null);
          return;
        }
        context.drawImage(image, 0, 0);
        const data = context.getImageData(0, 0, width, height).data;
        resolve(data.length === width * height * 4 ? { data, width, height } : null);
      } catch {
        resolve(null);
      }
    };
    image.onerror = () => resolve(null);
    image.src = src;
  });
}
