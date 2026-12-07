import { describe, expect, it } from "vitest";
import {
  coinSuffixOk,
  identityIsStoredForm,
  metadataUri,
  metadataUriAllowed,
  normalizeName,
  normalizeTicker,
  parseUnits,
  validUri,
  wholeSupply,
} from "@/lib/normalize";

describe("normalization", () => {
  it("trims and lowercases a printable name", () => {
    expect(normalizeName("  Hello World  ")).toBe("hello world");
    expect(normalizeName("a")).toBe("a");
    expect(normalizeName("")).toBeNull();
    expect(normalizeName("   ")).toBeNull();
    expect(normalizeName("a".repeat(33))).toBeNull();
    expect(normalizeName("has\nline")).toBeNull();
    expect(normalizeName("T\u0430mtry")).toBeNull();
  });

  it("uppercases an alphanumeric ticker and rejects symbols", () => {
    expect(normalizeTicker("doge")).toBe("DOGE");
    expect(normalizeTicker("A1")).toBe("A1");
    expect(normalizeTicker("")).toBeNull();
    expect(normalizeTicker("TOO-LONG-X")).toBeNull();
    expect(normalizeTicker("$BONK")).toBeNull();
    expect(normalizeTicker("no space")).toBeNull();
  });

  it("accepts only the stored spelling", () => {
    expect(identityIsStoredForm("doge coin", "DOGE")).toBe(true);
    expect(identityIsStoredForm("Doge Coin", "DOGE")).toBe(false);
    expect(identityIsStoredForm("doge coin", "doge")).toBe(false);
  });

  it("bounds whole supply and metadata URIs", () => {
    expect(wholeSupply("1000000")).toBe(1_000_000n);
    expect(wholeSupply("1000000000000")).toBe(1_000_000_000_000n);
    expect(wholeSupply("999999")).toBeNull();
    expect(wholeSupply("01000000")).toBeNull();
    expect(wholeSupply("1.5")).toBeNull();
    expect(validUri("https://example.invalid/a")).toBe(true);
    expect(validUri("")).toBe(false);
    expect(metadataUri("https://launch.example.invalid/m/1")).toBe("https://launch.example.invalid/m/1");
    expect(metadataUri("http://launch.example.invalid/m")).toBeNull();
    expect(metadataUri("javascript:alert(1)")).toBeNull();
    expect(metadataUri("https://user:pass@example.invalid/a")).toBeNull();
    expect(metadataUriAllowed("https://launch.example.invalid/m")).toBe(true);
    expect(metadataUriAllowed("ipfs://cid")).toBe(true);
    expect(metadataUriAllowed("https://user@launch.example.invalid/m")).toBe(false);
    expect(metadataUriAllowed("https://launch.example.invalid/a b")).toBe(false);
    expect(metadataUriAllowed("https://launch.example.invalid/a<b")).toBe(false);
    expect(metadataUriAllowed("https://launch.example.invalid/a>b")).toBe(false);
    expect(metadataUriAllowed("https://launch.example.invalid/a`b")).toBe(false);
    expect(metadataUriAllowed('https://launch.example.invalid/a"b')).toBe(false);
    expect(metadataUriAllowed("https://launch.example.invalid/a\\b")).toBe(false);
  });

  it("parses pair deposits in base units", () => {
    expect(parseUnits("1.5", 9)).toBe(1_500_000_000n);
    expect(parseUnits("0.1", 6)).toBe(100_000n);
    expect(parseUnits("01.0", 6)).toBeNull();
    expect(parseUnits("-1", 6)).toBeNull();
    expect(parseUnits("1.0000001", 6)).toBeNull();
  });

  it("checks visual suffixes without treating them as proof", () => {
    expect(coinSuffixOk("solana", "xxxtagc")).toBe(true);
    expect(coinSuffixOk("solana", "xxxTAGC")).toBe(false);
    expect(coinSuffixOk("robinhood", "0xabc7a6c")).toBe(true);
    expect(coinSuffixOk("robinhood", "0xabc7A6C")).toBe(false);
  });
});
