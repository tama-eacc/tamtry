import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import {
  CROP_VIEW,
  clampPan,
  clampZoom,
  coverScale,
  cropOutputSize,
  cropSourceRect,
  resetCrop,
} from "@/lib/crop";
import { imageOk } from "@/lib/media";

describe("square image crop", () => {
  it("covers a square viewport and keeps the crop inside the image", () => {
    expect(coverScale(800, 400, CROP_VIEW)).toBe(CROP_VIEW / 400);
    const rect = cropSourceRect(800, 400, CROP_VIEW, 1, 0, 0);
    expect(rect.sw).toBeCloseTo(rect.sh);
    expect(rect.sw).toBeCloseTo(400);
    expect(rect.sx).toBeCloseTo(200);
    expect(rect.sy).toBeCloseTo(0);
    expect(rect.sx + rect.sw).toBeLessThanOrEqual(800.0001);
    expect(rect.sy + rect.sh).toBeLessThanOrEqual(400.0001);
  });

  it("pans and zooms without leaving empty edges", () => {
    expect(clampZoom(0.2)).toBe(1);
    expect(clampZoom(9)).toBe(4);
    const pan = clampPan(800, 400, CROP_VIEW, 1, 10_000, -10_000);
    expect(pan.panX).toBeGreaterThan(0);
    expect(pan.panY).toBe(0);
    const moved = cropSourceRect(800, 400, CROP_VIEW, 1, pan.panX, pan.panY);
    expect(moved.sx).toBeCloseTo(0);
    const zoomed = cropSourceRect(800, 400, CROP_VIEW, 2, 0, 0);
    expect(zoomed.sw).toBeCloseTo(200);
    expect(zoomed.sh).toBeCloseTo(200);
    expect(resetCrop()).toEqual({ zoom: 1, panX: 0, panY: 0 });
    expect(cropOutputSize(1800)).toBe(1024);
    expect(cropOutputSize(200)).toBe(200);
  });

  it("keeps the existing upload checks and opens the crop tool from the launch form", () => {
    const png = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0, 0, 0, 0]);
    expect(imageOk(png, "image/png")).toBe(true);
    const svg = new TextEncoder().encode("<svg xmlns='http://www.w3.org/2000/svg'></svg>");
    expect(imageOk(svg, "image/svg+xml")).toBe(false);
    const launch = readFileSync(new URL("../components/launch-page.tsx", import.meta.url), "utf8");
    expect(launch).toContain("ImageCropDialog");
    expect(launch).toContain("imageOk(bytes, file.type)");
    expect(launch).toContain("Adjust image");
    const crop = readFileSync(new URL("../components/image-crop.tsx", import.meta.url), "utf8");
    expect(crop).toContain("imageOk(bytes, blob.type)");
    expect(crop).toContain("Apply");
    expect(crop).toContain("Cancel");
    expect(crop).toContain("Reset");
    expect(crop).toContain("canvas");
    expect(crop).toContain('role="dialog"');
    expect(crop).toContain("Escape");
    expect(crop).toContain('document.body.style.overflow = "hidden"');
    expect(crop).toContain("Zoom in");
    expect(crop).toContain("Zoom out");
    expect(crop).not.toContain("crop-preview");
    const css = readFileSync(new URL("../app/globals.css", import.meta.url), "utf8");
    expect(css).toContain(".crop-stage");
    expect(css).toContain("cursor: grab");
    expect(css).toContain("cursor: grabbing");
    expect(css).not.toContain(".crop-preview");
  });
});
