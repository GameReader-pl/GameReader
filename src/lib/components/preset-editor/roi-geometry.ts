import type { ReferenceFrame, RoiAnchor, RoiGeometry, RoiRect, UiScale } from "#lib/bindings.ts";

export type FitRect = {
  left: number;
  top: number;
  width: number;
  height: number;
};

export type RoiRectLike = {
  x: number | null | undefined;
  y: number | null | undefined;
  width: number | null | undefined;
  height: number | null | undefined;
};

export type PixelRect = {
  x: number;
  y: number;
  width: number;
  height: number;
};

export type Corner = "tl" | "tr" | "bl" | "br";

export const GEOMETRY_MODE = {
  Stretch: "stretch",
  Anchored: "anchored",
} as const satisfies Record<string, RoiGeometry["mode"]>;

export const UI_SCALE = {
  WithResolution: "with_resolution",
  Fixed: "fixed",
} as const satisfies Record<string, UiScale>;

export const ANCHOR = {
  TopLeft: "top_left",
  TopCenter: "top_center",
  TopRight: "top_right",
  CenterLeft: "center_left",
  Center: "center",
  CenterRight: "center_right",
  BottomLeft: "bottom_left",
  BottomCenter: "bottom_center",
  BottomRight: "bottom_right",
} as const satisfies Record<string, RoiAnchor>;

export const ANCHOR_GRID = [
  [ANCHOR.TopLeft, ANCHOR.TopCenter, ANCHOR.TopRight],
  [ANCHOR.CenterLeft, ANCHOR.Center, ANCHOR.CenterRight],
  [ANCHOR.BottomLeft, ANCHOR.BottomCenter, ANCHOR.BottomRight],
] as const satisfies readonly (readonly RoiAnchor[])[];

export const ANCHOR_UNIT = {
  [ANCHOR.TopLeft]: [0, 0],
  [ANCHOR.TopCenter]: [0.5, 0],
  [ANCHOR.TopRight]: [1, 0],
  [ANCHOR.CenterLeft]: [0, 0.5],
  [ANCHOR.Center]: [0.5, 0.5],
  [ANCHOR.CenterRight]: [1, 0.5],
  [ANCHOR.BottomLeft]: [0, 1],
  [ANCHOR.BottomCenter]: [0.5, 1],
  [ANCHOR.BottomRight]: [1, 1],
} as const satisfies Record<RoiAnchor, readonly [number, number]>;

export const ANCHOR_LABEL = {
  [ANCHOR.TopLeft]: "Góra lewo",
  [ANCHOR.TopCenter]: "Góra środek",
  [ANCHOR.TopRight]: "Góra prawo",
  [ANCHOR.CenterLeft]: "Środek lewo",
  [ANCHOR.Center]: "Środek",
  [ANCHOR.CenterRight]: "Środek prawo",
  [ANCHOR.BottomLeft]: "Dół lewo",
  [ANCHOR.BottomCenter]: "Dół środek",
  [ANCHOR.BottomRight]: "Dół prawo",
} as const satisfies Record<RoiAnchor, string>;

type AnchoredGeometry = Extract<RoiGeometry, { mode: typeof GEOMETRY_MODE.Anchored }>;

const clamp = (value: number, min: number, max: number): number =>
  Math.max(min, Math.min(max, value));

export function stretchGeometry(): RoiGeometry {
  return { mode: GEOMETRY_MODE.Stretch };
}

export function anchoredGeometry(
  reference: ReferenceFrame,
  anchor?: RoiAnchor,
  uiScale?: UiScale | null,
): RoiGeometry {
  return {
    mode: GEOMETRY_MODE.Anchored,
    reference: { ...reference },
    ...(anchor === undefined ? {} : { anchor }),
    // Carried exactly as given; unset stays absent, like Rust's
    // `skip_serializing_if`, so presets without it stay byte-identical.
    ...(uiScale == null ? {} : { ui_scale: uiScale }),
  };
}

/** The stored `ui_scale` of an anchored geometry, unset otherwise. */
export function storedUiScale(geometry: RoiGeometry): UiScale | undefined {
  return isAnchored(geometry) ? (geometry.ui_scale ?? undefined) : undefined;
}

/** The geometry's interface scaling; `with_resolution` unless set to fixed. */
export function uiScaleOf(geometry: RoiGeometry): UiScale {
  return isAnchored(geometry) && geometry.ui_scale === UI_SCALE.Fixed
    ? UI_SCALE.Fixed
    : UI_SCALE.WithResolution;
}

export function isAnchored(geometry: RoiGeometry): geometry is AnchoredGeometry {
  return geometry.mode === GEOMETRY_MODE.Anchored;
}

export function clamp01(value: number): number {
  if (!Number.isFinite(value)) return 0;
  return Math.max(0, Math.min(1, value));
}

function normalizedRect(rect: RoiRectLike): PixelRect {
  const x = rect.x ?? 0;
  const y = rect.y ?? 0;
  const width = rect.width ?? 0;
  const height = rect.height ?? 0;
  const xMin = clamp01(Math.min(x, x + width));
  const xMax = clamp01(Math.max(x, x + width));
  const yMin = clamp01(Math.min(y, y + height));
  const yMax = clamp01(Math.max(y, y + height));
  return { x: xMin, y: yMin, width: xMax - xMin, height: yMax - yMin };
}

function axisPosition(value: number): 0 | 0.5 | 1 {
  if (value < 1 / 3) return 0;
  if (value > 2 / 3) return 1;
  return 0.5;
}

export function inferAnchor(rect: RoiRectLike): RoiAnchor {
  const normalized = normalizedRect(rect);
  const unit = [
    axisPosition(normalized.x + normalized.width / 2),
    axisPosition(normalized.y + normalized.height / 2),
  ] as const;
  return (Object.entries(ANCHOR_UNIT) as Array<[RoiAnchor, readonly [number, number]]>).find(
    ([, value]) => value[0] === unit[0] && value[1] === unit[1],
  )![0];
}

function clampAxis(origin: number, extent: number, target: number): [number, number] {
  if (target <= 0) return [0, 0];
  const clampedOrigin = clamp(Math.round(origin), 0, target - 1);
  const clampedExtent = Math.min(target - clampedOrigin, Math.max(1, Math.round(extent)));
  return [clampedOrigin, clampedExtent];
}

function clampIntoTarget(
  x: number,
  y: number,
  width: number,
  height: number,
  targetWidth: number,
  targetHeight: number,
): PixelRect {
  const [clampedX, clampedWidth] = clampAxis(x, width, targetWidth);
  const [clampedY, clampedHeight] = clampAxis(y, height, targetHeight);
  return { x: clampedX, y: clampedY, width: clampedWidth, height: clampedHeight };
}

export function mapSpecToFramePx(
  rect: RoiRectLike,
  geometry: RoiGeometry,
  frameWidth: number,
  frameHeight: number,
): PixelRect {
  const normalized = normalizedRect(rect);
  if (
    !isAnchored(geometry) ||
    geometry.reference.width < 1 ||
    geometry.reference.height < 1 ||
    frameWidth < 1 ||
    frameHeight < 1
  ) {
    return clampIntoTarget(
      normalized.x * frameWidth,
      normalized.y * frameHeight,
      normalized.width * frameWidth,
      normalized.height * frameHeight,
      frameWidth,
      frameHeight,
    );
  }

  const reference = geometry.reference;
  const anchor = geometry.anchor ?? inferAnchor(normalized);
  const [anchorX, anchorY] = ANCHOR_UNIT[anchor];
  // Mirrors `RoiSpec::to_pixels`: a fixed-size interface keeps the reference
  // crop's pixels, anything else scales by the smaller axis ratio.
  const scale =
    geometry.ui_scale === UI_SCALE.Fixed
      ? 1
      : Math.min(frameWidth / reference.width, frameHeight / reference.height);
  const referenceX = normalized.x * reference.width;
  const referenceY = normalized.y * reference.height;

  return clampIntoTarget(
    anchorX * frameWidth + (referenceX - anchorX * reference.width) * scale,
    anchorY * frameHeight + (referenceY - anchorY * reference.height) * scale,
    normalized.width * reference.width * scale,
    normalized.height * reference.height * scale,
    frameWidth,
    frameHeight,
  );
}

export function mapSpecToFrameNormalized(
  rect: RoiRect,
  geometry: RoiGeometry,
  frameWidth: number,
  frameHeight: number,
): RoiRect {
  const pixels = mapSpecToFramePx(rect, geometry, frameWidth, frameHeight);
  if (frameWidth < 1 || frameHeight < 1) {
    return { x: 0, y: 0, width: 0, height: 0 };
  }
  return {
    x: pixels.x / frameWidth,
    y: pixels.y / frameHeight,
    width: pixels.width / frameWidth,
    height: pixels.height / frameHeight,
  };
}

export function fitContain(cw: number, ch: number, iw: number, ih: number): FitRect | null {
  if (!cw || !ch || !iw || !ih) return null;
  const imgAspect = iw / ih;
  const containerAspect = cw / ch;
  if (imgAspect > containerAspect) {
    const dh = cw / imgAspect;
    return { left: 0, top: (ch - dh) / 2, width: cw, height: dh };
  }
  const dw = ch * imgAspect;
  return { left: (cw - dw) / 2, top: 0, width: dw, height: ch };
}

export function roiToScreen(
  rect: RoiRectLike,
  fit: FitRect,
): {
  left: number;
  top: number;
  width: number;
  height: number;
} {
  const left = fit.left + (rect.x ?? 0) * fit.width;
  const top = fit.top + (rect.y ?? 0) * fit.height;
  const width = (rect.width ?? 0) * fit.width;
  const height = (rect.height ?? 0) * fit.height;
  return { left, top, width, height };
}

export function cornerToScreen(
  corner: Corner,
  rect: RoiRectLike,
  fit: FitRect,
): {
  left: number;
  top: number;
} {
  const x = rect.x ?? 0;
  const y = rect.y ?? 0;
  const width = rect.width ?? 0;
  const height = rect.height ?? 0;
  let cornerX = 0;
  let cornerY = 0;
  switch (corner) {
    case "tl":
      cornerX = x * fit.width;
      cornerY = y * fit.height;
      break;
    case "tr":
      cornerX = (x + width) * fit.width;
      cornerY = y * fit.height;
      break;
    case "bl":
      cornerX = x * fit.width;
      cornerY = (y + height) * fit.height;
      break;
    case "br":
      cornerX = (x + width) * fit.width;
      cornerY = (y + height) * fit.height;
      break;
  }
  return { left: fit.left + cornerX, top: fit.top + cornerY };
}

export function clampRect(rect: RoiRectLike): PixelRect {
  const x = clamp01(rect.x ?? 0);
  const y = clamp01(rect.y ?? 0);
  const width = clamp01(rect.width ?? 0);
  const height = clamp01(rect.height ?? 0);
  return { x, y, width, height };
}

export function pixelToNormalized(px: number, py: number, fit: FitRect): { x: number; y: number } {
  return {
    x: clamp01(px / fit.width),
    y: clamp01(py / fit.height),
  };
}

export function canvasClientToImagePx(
  clientX: number,
  clientY: number,
  containerRect: DOMRect,
  containerW: number,
  containerH: number,
  fit: FitRect,
): { x: number; y: number } | null {
  if (!fit || containerRect.width === 0 || containerRect.height === 0) return null;
  const borderLeft = (containerRect.width - containerW) / 2;
  const borderTop = (containerRect.height - containerH) / 2;
  const x = clientX - containerRect.left - borderLeft - fit.left;
  const y = clientY - containerRect.top - borderTop - fit.top;
  return {
    x: clamp(x, 0, fit.width),
    y: clamp(y, 0, fit.height),
  };
}

/**
 * Maps a pointer in the viewport to one source pixel of the fitted image.
 *
 * The preview is letterboxed inside its container, so a pointer outside the
 * fitted rectangle returns `null` rather than clamping to an edge pixel. The
 * returned coordinates are in the source frame's pixel space — never the
 * scaled preview's — which is what screenshot colour sampling reads from the
 * full-resolution Canvas 2D copy.
 */
export function clientToImagePixel(
  clientX: number,
  clientY: number,
  containerRect: DOMRect,
  containerW: number,
  containerH: number,
  fit: FitRect,
  imageWidth: number,
  imageHeight: number,
): { x: number; y: number } | null {
  if (
    !fit ||
    containerRect.width === 0 ||
    containerRect.height === 0 ||
    fit.width <= 0 ||
    fit.height <= 0 ||
    imageWidth < 1 ||
    imageHeight < 1
  ) {
    return null;
  }
  const borderLeft = (containerRect.width - containerW) / 2;
  const borderTop = (containerRect.height - containerH) / 2;
  const x = clientX - containerRect.left - borderLeft - fit.left;
  const y = clientY - containerRect.top - borderTop - fit.top;
  if (x < 0 || y < 0 || x >= fit.width || y >= fit.height) return null;
  return {
    x: Math.min(imageWidth - 1, Math.floor((x / fit.width) * imageWidth)),
    y: Math.min(imageHeight - 1, Math.floor((y / fit.height) * imageHeight)),
  };
}
