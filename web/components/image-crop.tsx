"use client";

import { useEffect, useRef, useState, type KeyboardEvent as ReactKeyboardEvent, type PointerEvent as ReactPointerEvent } from "react";
import {
  CROP_VIEW,
  MAX_ZOOM,
  MIN_ZOOM,
  clampPan,
  clampZoom,
  cropOutputSize,
  cropSourceRect,
  resetCrop,
} from "@/lib/crop";
import { imageOk, MAX_IMAGE_BYTES } from "@/lib/media";

const ZOOM_STEP = 0.1;
const PAN_STEP = 12;

type CropDialogProps = {
  src: string;
  onApply: (file: File, previewUrl: string) => void;
  onCancel: () => void;
};

export function ImageCropDialog({ src, onApply, onCancel }: CropDialogProps) {
  const imageRef = useRef<HTMLImageElement | null>(null);
  const stageRef = useRef<HTMLDivElement | null>(null);
  const drag = useRef<{ x: number; y: number; panX: number; panY: number } | null>(null);
  const [size, setSize] = useState({ width: 0, height: 0 });
  const [view, setView] = useState(CROP_VIEW);
  const [zoom, setZoom] = useState(1);
  const [panX, setPanX] = useState(0);
  const [panY, setPanY] = useState(0);
  const [dragging, setDragging] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const ready = size.width > 0 && size.height > 0 && view > 0;
  const pan = ready ? clampPan(size.width, size.height, view, zoom, panX, panY) : { panX: 0, panY: 0 };

  function applyPan(nextX: number, nextY: number, nextZoom = zoom, nextView = view) {
    if (!ready) return;
    const next = clampPan(size.width, size.height, nextView, nextZoom, nextX, nextY);
    setPanX(next.panX);
    setPanY(next.panY);
  }

  function applyZoom(nextZoom: number) {
    const next = clampZoom(nextZoom);
    setZoom(next);
    applyPan(pan.panX, pan.panY, next);
  }

  function onPointerDown(event: ReactPointerEvent<HTMLDivElement>) {
    event.currentTarget.setPointerCapture(event.pointerId);
    drag.current = { x: event.clientX, y: event.clientY, panX: pan.panX, panY: pan.panY };
    setDragging(true);
  }

  function onPointerMove(event: ReactPointerEvent<HTMLDivElement>) {
    if (!drag.current) return;
    applyPan(drag.current.panX + (event.clientX - drag.current.x), drag.current.panY + (event.clientY - drag.current.y));
  }

  function onPointerUp() {
    drag.current = null;
    setDragging(false);
  }

  function onStageKeyDown(event: ReactKeyboardEvent<HTMLDivElement>) {
    const step = event.shiftKey ? PAN_STEP * 2 : PAN_STEP;
    if (event.key === "ArrowLeft") {
      event.preventDefault();
      applyPan(pan.panX + step, pan.panY);
    } else if (event.key === "ArrowRight") {
      event.preventDefault();
      applyPan(pan.panX - step, pan.panY);
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      applyPan(pan.panX, pan.panY + step);
    } else if (event.key === "ArrowDown") {
      event.preventDefault();
      applyPan(pan.panX, pan.panY - step);
    } else if (event.key === "+" || event.key === "=") {
      event.preventDefault();
      applyZoom(zoom + ZOOM_STEP);
    } else if (event.key === "-" || event.key === "_") {
      event.preventDefault();
      applyZoom(zoom - ZOOM_STEP);
    }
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
      const rect = cropSourceRect(source.naturalWidth, source.naturalHeight, view, zoom, pan.panX, pan.panY);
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

  useEffect(() => {
    const stage = stageRef.current;
    if (!stage) return;
    const measure = () => {
      const next = stage.getBoundingClientRect().width;
      if (next > 0) setView(next);
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(stage);
    return () => observer.disconnect();
  }, []);

  useEffect(() => {
    const stage = stageRef.current;
    if (!stage) return;
    const onWheel = (event: WheelEvent) => {
      event.preventDefault();
      if (!ready) return;
      const next = clampZoom(zoom * Math.exp(-event.deltaY * 0.0018));
      setZoom(next);
      const clamped = clampPan(size.width, size.height, view, next, pan.panX, pan.panY);
      setPanX(clamped.panX);
      setPanY(clamped.panY);
    };
    stage.addEventListener("wheel", onWheel, { passive: false });
    return () => stage.removeEventListener("wheel", onWheel);
  }, [ready, zoom, pan.panX, pan.panY, view, size.width, size.height]);

  useEffect(() => {
    function onKey(event: KeyboardEvent) {
      if (event.key === "Escape") {
        event.preventDefault();
        onCancel();
      }
    }
    const previousOverflow = document.body.style.overflow;
    document.body.style.overflow = "hidden";
    window.addEventListener("keydown", onKey);
    stageRef.current?.focus();
    return () => {
      document.body.style.overflow = previousOverflow;
      window.removeEventListener("keydown", onKey);
    };
  }, [onCancel]);

  const zoomLabel = `${Math.round(zoom * 100)}%`;

  return (
    <div className="page veil crop-veil" role="dialog" aria-modal="true" aria-labelledby="crop-title" aria-describedby="crop-help" style={{ position: "fixed", inset: 0, zIndex: 60, overflow: "auto" }}>
      <div className="glass crop-card">
        <h2 id="crop-title" className="serif-line">Adjust image</h2>
        <p id="crop-help" className="fine">Drag to frame a square crop. Zoom if you need a tighter crop.</p>
        <div
          ref={stageRef}
          className={`crop-stage${dragging ? " is-dragging" : ""}`}
          tabIndex={0}
          aria-label="Square crop. Drag or use arrow keys to reposition. Scroll or use plus and minus to zoom."
          onPointerDown={onPointerDown}
          onPointerMove={onPointerMove}
          onPointerUp={onPointerUp}
          onPointerCancel={onPointerUp}
          onKeyDown={onStageKeyDown}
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
            style={ready ? imageStyle(size.width, size.height, view, zoom, pan.panX, pan.panY) : { opacity: 0 }}
          />
          <div className="crop-grid" aria-hidden="true" />
        </div>
        <div className="crop-zoom">
          <button type="button" className="ghost crop-zoom-btn" aria-label="Zoom out" disabled={!ready || zoom <= MIN_ZOOM} onClick={() => applyZoom(zoom - ZOOM_STEP)}>−</button>
          <input
            className="crop-zoom-slider"
            type="range"
            min={MIN_ZOOM}
            max={MAX_ZOOM}
            step={0.01}
            value={zoom}
            aria-label="Zoom"
            aria-valuemin={MIN_ZOOM}
            aria-valuemax={MAX_ZOOM}
            aria-valuenow={zoom}
            aria-valuetext={zoomLabel}
            onChange={(event) => applyZoom(Number(event.target.value))}
          />
          <button type="button" className="ghost crop-zoom-btn" aria-label="Zoom in" disabled={!ready || zoom >= MAX_ZOOM} onClick={() => applyZoom(zoom + ZOOM_STEP)}>+</button>
          <span className="crop-zoom-value" aria-live="polite">{zoomLabel}</span>
        </div>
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

function imageStyle(width: number, height: number, view: number, zoom: number, panX: number, panY: number) {
  const rect = cropSourceRect(width, height, view, zoom, panX, panY);
  const scale = view / rect.sw;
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
