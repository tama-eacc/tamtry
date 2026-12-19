"use client";

import { useRef, useState, type PointerEvent as ReactPointerEvent } from "react";
import {
  CROP_VIEW,
  clampPan,
  clampZoom,
  cropOutputSize,
  cropSourceRect,
  resetCrop,
} from "@/lib/crop";
import { imageOk, MAX_IMAGE_BYTES } from "@/lib/media";

type CropDialogProps = {
  src: string;
  onApply: (file: File, previewUrl: string) => void;
  onCancel: () => void;
};

export function ImageCropDialog({ src, onApply, onCancel }: CropDialogProps) {
  const imageRef = useRef<HTMLImageElement | null>(null);
  const drag = useRef<{ x: number; y: number; panX: number; panY: number } | null>(null);
  const [size, setSize] = useState({ width: 0, height: 0 });
  const [zoom, setZoom] = useState(1);
  const [panX, setPanX] = useState(0);
  const [panY, setPanY] = useState(0);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const ready = size.width > 0 && size.height > 0;

  function applyPan(nextX: number, nextY: number, nextZoom = zoom) {
    if (!ready) return;
    const pan = clampPan(size.width, size.height, CROP_VIEW, nextZoom, nextX, nextY);
    setPanX(pan.panX);
    setPanY(pan.panY);
  }

  function onPointerDown(event: ReactPointerEvent<HTMLDivElement>) {
    event.currentTarget.setPointerCapture(event.pointerId);
    drag.current = { x: event.clientX, y: event.clientY, panX, panY };
  }

  function onPointerMove(event: ReactPointerEvent<HTMLDivElement>) {
    if (!drag.current) return;
    applyPan(drag.current.panX + (event.clientX - drag.current.x), drag.current.panY + (event.clientY - drag.current.y));
  }

  function onPointerUp() {
    drag.current = null;
  }

  async function apply() {
    const source = imageRef.current;
    if (!source || !source.naturalWidth || !source.naturalHeight) {
      setError("The image could not be read.");
      return;
    }
    setBusy(true);
    setError(null);
    try {
      const rect = cropSourceRect(source.naturalWidth, source.naturalHeight, CROP_VIEW, zoom, panX, panY);
      const output = cropOutputSize(rect.sw);
      const canvas = document.createElement("canvas");
      canvas.width = output;
      canvas.height = output;
      const context = canvas.getContext("2d");
      if (!context) throw new Error("This browser cannot crop the image.");
      context.drawImage(source, rect.sx, rect.sy, rect.sw, rect.sh, 0, 0, output, output);
      const blob = await encodeCrop(canvas);
      const bytes = new Uint8Array(await blob.arrayBuffer());
      if (!imageOk(bytes, blob.type)) {
        throw new Error("Use a PNG, JPEG, WEBP, or GIF under 2 MB. SVG is rejected.");
      }
      const file = new File([blob], blob.type === "image/jpeg" ? "coin.jpg" : "coin.png", { type: blob.type });
      onApply(file, URL.createObjectURL(blob));
    } catch (err) {
      setError(err instanceof Error ? err.message : "The image could not be cropped.");
    } finally {
      setBusy(false);
    }
  }

  const rect = ready ? cropSourceRect(size.width, size.height, CROP_VIEW, zoom, panX, panY) : null;
  const previewScale = rect ? CROP_VIEW / rect.sw : 1;

  return (
    <div className="page veil crop-veil" role="dialog" aria-modal="true" aria-labelledby="crop-title" style={{ position: "fixed", inset: 0, zIndex: 60, overflow: "auto" }}>
      <div className="glass crop-card">
        <h2 id="crop-title" className="serif-line" style={{ fontSize: "2.4rem" }}>Adjust image</h2>
        <p className="fine">Drag to frame a square crop. Zoom if you need a tighter crop.</p>
        <div className="crop-layout">
          <div
            className="crop-stage"
            onPointerDown={onPointerDown}
            onPointerMove={onPointerMove}
            onPointerUp={onPointerUp}
            onPointerCancel={onPointerUp}
          >
            {/* eslint-disable-next-line @next/next/no-img-element -- blob source, static export has no image optimizer */}
            <img
              ref={imageRef}
              src={src}
              alt=""
              draggable={false}
              onLoad={(event) => {
                setSize({
                  width: event.currentTarget.naturalWidth,
                  height: event.currentTarget.naturalHeight,
                });
              }}
              style={ready ? imageStyle(size.width, size.height, zoom, panX, panY) : { opacity: 0 }}
            />
          </div>
          <div className="crop-preview" aria-hidden="true">
            {ready && rect ? (
              // eslint-disable-next-line @next/next/no-img-element -- live crop preview of a blob URL
              <img
                src={src}
                alt=""
                draggable={false}
                style={{
                  width: `${size.width * previewScale}px`,
                  height: `${size.height * previewScale}px`,
                  transform: `translate(${-rect.sx * previewScale}px, ${-rect.sy * previewScale}px)`,
                }}
              />
            ) : null}
          </div>
        </div>
        <label className="field">
          <span>Zoom</span>
          <input
            type="range"
            min={1}
            max={4}
            step={0.01}
            value={zoom}
            onChange={(event) => {
              const next = clampZoom(Number(event.target.value));
              setZoom(next);
              applyPan(panX, panY, next);
            }}
          />
        </label>
        {error ? <p className="error" role="alert">{error}</p> : null}
        <div className="row-actions">
          <button type="button" className="ghost" onClick={() => {
            const next = resetCrop();
            setZoom(next.zoom);
            setPanX(next.panX);
            setPanY(next.panY);
          }}>Reset</button>
          <button type="button" className="ghost" onClick={onCancel}>Cancel</button>
          <button type="button" className="magenta" disabled={!ready || busy} onClick={() => void apply()}>{busy ? "Working" : "Apply"}</button>
        </div>
      </div>
    </div>
  );
}

function imageStyle(width: number, height: number, zoom: number, panX: number, panY: number) {
  const rect = cropSourceRect(width, height, CROP_VIEW, zoom, panX, panY);
  const scale = CROP_VIEW / rect.sw;
  return {
    width: `${width * scale}px`,
    height: `${height * scale}px`,
    transform: `translate(${-rect.sx * scale}px, ${-rect.sy * scale}px)`,
  };
}

async function encodeCrop(canvas: HTMLCanvasElement): Promise<Blob> {
  const png = await canvasBlob(canvas, "image/png");
  if (png && png.size > 0 && png.size <= MAX_IMAGE_BYTES) return png;
  for (const quality of [0.92, 0.8, 0.7]) {
    const jpeg = await canvasBlob(canvas, "image/jpeg", quality);
    if (jpeg && jpeg.size > 0 && jpeg.size <= MAX_IMAGE_BYTES) return jpeg;
  }
  throw new Error("Use a PNG, JPEG, WEBP, or GIF under 2 MB. SVG is rejected.");
}

function canvasBlob(canvas: HTMLCanvasElement, type: string, quality?: number): Promise<Blob | null> {
  return new Promise((resolve) => {
    canvas.toBlob((blob) => resolve(blob), type, quality);
  });
}
