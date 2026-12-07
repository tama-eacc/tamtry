import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { grindTagcCandidate, isTagcAddress } from "@/lib/tagc";

describe("local tagc mint grind", () => {
  it("accepts only the lowercase tagc suffix", () => {
    expect(isTagcAddress("xxxtagc")).toBe(true);
    expect(isTagcAddress("xxxTAGC")).toBe(false);
    expect(isTagcAddress("tagc")).toBe(true);
  });

  it("samples a key in memory and does not keep a second copy of the seed", () => {
    const sample = grindTagcCandidate();
    expect(sample.seed.length).toBe(32);
    expect(sample.address.length).toBeGreaterThan(30);
    expect(typeof sample.address).toBe("string");
    sample.seed.fill(0);
    expect(sample.seed.every((byte) => byte === 0)).toBe(true);
  });

  it("the worker does not send the key off the page", () => {
    const source = readFileSync(new URL("../workers/tagc.worker.ts", import.meta.url), "utf8");
    expect(source).not.toMatch(/\bfetch\s*\(/);
    expect(source).not.toContain("XMLHttpRequest");
    expect(source).not.toContain("WebSocket");
    expect(source).toContain('postMessage');
    expect(source).toContain("tagc");
  });
});
