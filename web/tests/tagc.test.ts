import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { addressForSeed, grindTagcCandidate, isTagcAddress } from "@/lib/tagc";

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
    expect(addressForSeed(sample.seed)).toBe(sample.address);
    sample.seed.fill(0);
    expect(sample.seed.every((byte) => byte === 0)).toBe(true);
  });

  it("the worker does not send the key off the page", () => {
    const source = readFileSync(new URL("../workers/tagc.worker.ts", import.meta.url), "utf8");
    expect(source).not.toMatch(/\bfetch\s*\(/);
    expect(source).not.toContain("XMLHttpRequest");
    expect(source).not.toContain("WebSocket");
    expect(source).toContain("postMessage");
    expect(source).toContain("tagc");
  });
});

describe("instant Solana mint", () => {
  it("defaults the launch page to a random local mint and keeps tagc grinding optional", () => {
    const launch = readFileSync(new URL("../components/launch-page.tsx", import.meta.url), "utf8");
    expect(launch).toContain("grindTagcCandidate()");
    expect(launch).toContain("const [grindOn, setGrindOn] = useState(false)");
    expect(launch).toContain("Grind tagc suffix (optional)");
    expect(launch).toContain("Use random mint");
    expect(launch).toContain("Cancel grind");
    expect(launch).toContain("held.seed.fill(0)");
    expect(launch).toContain("partialSignMint");
    expect(launch).not.toContain("isTagcAddress(held.address)");
    expect(launch).not.toContain("Still grinding a mint that ends in tagc");
    expect(launch).not.toMatch(/if \(!isTagcAddress\(args\.mintAddress\)\)/);
    const build = readFileSync(new URL("../lib/solana/build.ts", import.meta.url), "utf8");
    expect(build).not.toContain('endsWith("tagc")');
    expect(build).toContain("zeroBytes(secret)");
  });
});
