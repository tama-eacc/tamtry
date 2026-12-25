import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

describe("launch confirmation wiring", () => {
  it("does not disable SummaryDialog confirm with the launch busy flag", () => {
    const launch = readFileSync(new URL("../components/launch-page.tsx", import.meta.url), "utf8");
    const dialog = readFileSync(new URL("../components/dialog.tsx", import.meta.url), "utf8");
    const coin = readFileSync(new URL("../components/coin-page.tsx", import.meta.url), "utf8");
    expect(launch).toContain("disabled={busy}");
    expect(launch).not.toContain("busy={busy}");
    expect(dialog).not.toContain("busy");
    expect(dialog).toContain("submittedRef");
    expect(coin).toContain("<SummaryDialog");
    expect(coin).not.toContain("confirmLabel");
    expect(launch).toContain('confirmLabel: "Sign challenge"');
    expect(launch).toContain('confirmLabel: "Wrap SOL"');
    expect(launch).toContain('confirmLabel: "Open wallet"');
    expect(launch).toContain('confirmLabel: "Close and return SOL"');
  });
});
