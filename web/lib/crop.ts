export const CROP_VIEW = 320;
export const CROP_OUTPUT = 1024;
export const MIN_ZOOM = 1;
export const MAX_ZOOM = 4;

export type CropRect = {
  sx: number;
  sy: number;
  sw: number;
  sh: number;
};

export function clamp(value: number, min: number, max: number): number {
  if (!Number.isFinite(value)) return min;
  const next = Math.min(max, Math.max(min, value));
  return Object.is(next, -0) ? 0 : next;
}

export function clampZoom(zoom: number): number {
  return clamp(zoom, MIN_ZOOM, MAX_ZOOM);
}

/** Scale that makes the image cover a square viewport. */
export function coverScale(imageWidth: number, imageHeight: number, view: number): number {
  if (imageWidth <= 0 || imageHeight <= 0 || view <= 0) return 1;
  return Math.max(view / imageWidth, view / imageHeight);
}

export function clampPan(
  imageWidth: number,
  imageHeight: number,
  view: number,
  zoom: number,
  panX: number,
  panY: number,
): { panX: number; panY: number } {
  const scale = coverScale(imageWidth, imageHeight, view) * clampZoom(zoom);
  const drawnWidth = imageWidth * scale;
  const drawnHeight = imageHeight * scale;
  const maxX = Math.max(0, (drawnWidth - view) / 2);
  const maxY = Math.max(0, (drawnHeight - view) / 2);
  return {
    panX: clamp(panX, -maxX, maxX),
    panY: clamp(panY, -maxY, maxY),
  };
}

/**
 * Source rectangle, in image pixels, that fills a 1:1 viewport after cover,
 * zoom, and pan. The result is always square.
 */
export function cropSourceRect(
  imageWidth: number,
  imageHeight: number,
  view: number,
  zoom: number,
  panX: number,
  panY: number,
): CropRect {
  const pan = clampPan(imageWidth, imageHeight, view, zoom, panX, panY);
  const scale = coverScale(imageWidth, imageHeight, view) * clampZoom(zoom);
  const drawnWidth = imageWidth * scale;
  const drawnHeight = imageHeight * scale;
  const left = (view - drawnWidth) / 2 + pan.panX;
  const top = (view - drawnHeight) / 2 + pan.panY;
  const sw = view / scale;
  const sh = view / scale;
  return {
    sx: clamp(-left / scale, 0, Math.max(0, imageWidth - sw)),
    sy: clamp(-top / scale, 0, Math.max(0, imageHeight - sh)),
    sw,
    sh,
  };
}

export function cropOutputSize(sourceSide: number): number {
  if (!Number.isFinite(sourceSide) || sourceSide <= 0) return 1;
  return Math.max(1, Math.min(CROP_OUTPUT, Math.round(sourceSide)));
}

export function resetCrop(): { zoom: number; panX: number; panY: number } {
  return { zoom: MIN_ZOOM, panX: 0, panY: 0 };
}
