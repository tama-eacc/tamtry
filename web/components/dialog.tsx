"use client";

import { useEffect, useRef } from "react";

export type SummaryRow = [string, string];

export function SummaryDialog({
  title,
  rows,
  body,
  confirmLabel,
  onConfirm,
  onClose,
  busy,
}: {
  title: string;
  rows: SummaryRow[];
  body?: string;
  confirmLabel?: string;
  onConfirm?: () => void;
  onClose: () => void;
  busy?: boolean;
}) {
  const ref = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    const dialog = ref.current;
    if (!dialog) return;
    if (!dialog.open) dialog.showModal();
    return () => {
      if (dialog.open) dialog.close();
    };
  }, []);
  return (
    <dialog ref={ref} aria-labelledby="summary-title" onCancel={(event) => { event.preventDefault(); onClose(); }}>
      <h2 id="summary-title" className="display-line" style={{ fontSize: "2.4rem" }}>{title}</h2>
      {rows.map(([label, value]) => (
        <div className="summary-row" key={label}>
          <span>{label}</span>
          <span>{value}</span>
        </div>
      ))}
      {body ? <pre>{body}</pre> : null}
      <div className="row-actions">
        <button type="button" className="ghost" onClick={onClose}>Close</button>
        {confirmLabel && onConfirm ? (
          <button type="button" className="magenta" disabled={busy} onClick={onConfirm}>{confirmLabel}</button>
        ) : null}
      </div>
    </dialog>
  );
}
