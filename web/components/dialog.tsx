"use client";

import { useEffect, useRef, useState } from "react";

export type SummaryRow = [string, string];

export function SummaryDialog({
  title,
  rows,
  body,
  confirmLabel,
  onConfirm,
  onClose,
}: {
  title: string;
  rows: SummaryRow[];
  body?: string;
  confirmLabel?: string;
  onConfirm?: () => void;
  onClose: () => void;
}) {
  const ref = useRef<HTMLDialogElement>(null);
  const submittedRef = useRef(false);
  const [submitted, setSubmitted] = useState(false);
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
      <div className="sheet-header">
        <h2 id="summary-title">{title}</h2>
      </div>
      <div className="sheet-body">
        {rows.map(([label, value]) => (
          <div className="summary-row" key={label}>
            <span>{label}</span>
            <span>{value}</span>
          </div>
        ))}
        {body ? <pre>{body}</pre> : null}
      </div>
      <div className="sheet-footer">
        <button type="button" className="ghost" onClick={onClose}>Close</button>
        {confirmLabel && onConfirm ? (
          <button
            type="button"
            className="primary"
            disabled={submitted}
            onClick={() => {
              if (submittedRef.current) return;
              submittedRef.current = true;
              setSubmitted(true);
              onConfirm();
            }}
          >
            {confirmLabel}
          </button>
        ) : null}
      </div>
    </dialog>
  );
}
