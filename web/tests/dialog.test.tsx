/** @vitest-environment happy-dom */

import "./dialog-setup";
import { act, type ReactElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vitest";
import { SummaryDialog } from "@/components/dialog";

const roots: Array<{ root: Root; host: HTMLDivElement }> = [];

function render(ui: ReactElement) {
  const host = document.createElement("div");
  document.body.appendChild(host);
  const root = createRoot(host);
  act(() => {
    root.render(ui);
  });
  roots.push({ root, host });
  return host;
}

function confirmButton(label: string): HTMLButtonElement {
  const button = [...document.querySelectorAll("button")].find((node) => node.textContent === label);
  if (!(button instanceof HTMLButtonElement)) throw new Error(`missing ${label}`);
  return button;
}

afterEach(() => {
  while (roots.length) {
    const current = roots.pop();
    if (!current) break;
    act(() => {
      current.root.unmount();
    });
    current.host.remove();
  }
});

describe("summary dialog confirm", () => {
  it.each([
    ["Sign the challenge", "Sign challenge"],
    ["Wrap SOL first", "Wrap SOL"],
    ["Create the coin", "Open wallet"],
    ["Close the WSOL account", "Close and return SOL"],
  ] as const)("keeps %s / %s enabled and clickable", (title, confirmLabel) => {
    const onConfirm = vi.fn();
    render(
      <SummaryDialog
        title={title}
        rows={[["Chain", "Solana"]]}
        confirmLabel={confirmLabel}
        onConfirm={onConfirm}
        onClose={() => undefined}
      />,
    );
    const button = confirmButton(confirmLabel);
    expect(button.disabled).toBe(false);
    act(() => {
      button.click();
    });
    expect(onConfirm).toHaveBeenCalledTimes(1);
    expect(confirmButton(confirmLabel).disabled).toBe(true);
    act(() => {
      confirmButton(confirmLabel).click();
    });
    expect(onConfirm).toHaveBeenCalledTimes(1);
  });

  it("leaves a review-only prompt without a confirm button", () => {
    render(
      <SummaryDialog
        title="Review the swap"
        rows={[["Side", "buy"]]}
        body="Simulation succeeded. The wallet is not open yet."
        onClose={() => undefined}
      />,
    );
    expect([...document.querySelectorAll("button")].map((node) => node.textContent)).toEqual(["Close"]);
  });
});
