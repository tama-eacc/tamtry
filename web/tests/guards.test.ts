import { describe, expect, it } from "vitest";
import { decodeFunctionData } from "viem";
import { erc20Abi } from "@/lib/evm/calls";
import {
  assertClientDeadline,
  assertFactoryRegistry,
  exactPairApprove,
  prepareSwapQuote,
  quoteForMint,
  requireMinOut,
  slippageBps,
} from "@/lib/guards";
import type { QuoteAsset } from "@/lib/config";
import { readConfig } from "@/lib/config";

const QUOTES: QuoteAsset[] = [
  {
    symbol: "SOL",
    address: "So11111111111111111111111111111111111111112",
    decimals: 9,
    tokenProgram: "spl",
    wrapNative: true,
  },
  {
    symbol: "USDC",
    address: "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v",
    decimals: 6,
    tokenProgram: "token2022",
    wrapNative: false,
  },
];

describe("M2 slippage and minimum out", () => {
  it("refuses a missing minimum and a zero minimum", () => {
    expect(() => requireMinOut(null)).toThrow(/Minimum out/);
    expect(() => requireMinOut(0n)).toThrow(/Minimum out/);
    expect(requireMinOut(5n)).toBe(5n);
  });

  it("caps slippage at 5 percent and requires confirmation above 1 percent", () => {
    expect(slippageBps("1", false)).toBe(100);
    expect(slippageBps("0.5", false)).toBe(50);
    expect(() => slippageBps("1.5", false)).toThrow(/confirmation/);
    expect(slippageBps("1.5", true)).toBe(150);
    expect(() => slippageBps("5.1", true)).toThrow(/capped at 5%/);
    expect(slippageBps("5", true)).toBe(500);
  });

  it("quotes from the reserves passed in and does not invent a zero minimum", () => {
    const floor = prepareSwapQuote({
      side: "buy",
      coinReserve: 1_000_000n * 1_000_000n,
      quoteReserve: 1_000_000_000n,
      amountIn: 1_000_000n,
      slippagePercent: "1",
      confirmedHigh: false,
    });
    expect(floor > 0n).toBe(true);
    expect(() => prepareSwapQuote({
      side: "buy",
      coinReserve: 0n,
      quoteReserve: 0n,
      amountIn: 1n,
      slippagePercent: "1",
      confirmedHigh: false,
    })).toThrow(/cannot quote/);
  });

  it("rejects a deadline that has already passed", () => {
    const start = 1_000_000;
    expect(assertClientDeadline("2", start, start + 60_000)).toBe(start + 120_000);
    expect(() => assertClientDeadline("2", start, start + 120_001)).toThrow(/passed/);
    expect(() => assertClientDeadline("0", start, start)).toThrow(/between 1 and 30/);
  });
});

describe("M3 factory registry", () => {
  it("rejects a coin that is not marked isCoin on the factory", () => {
    expect(() => assertFactoryRegistry(false)).toThrow(/registry/);
    expect(() => assertFactoryRegistry(true)).not.toThrow();
  });
});

describe("M5 whitelist decimals and token program", () => {
  it("uses the whitelist entry and refuses an unknown mint", () => {
    const sol = quoteForMint("So11111111111111111111111111111111111111112", QUOTES);
    expect(sol.decimals).toBe(9);
    expect(sol.tokenProgram).toBe("spl");
    const usdc = quoteForMint("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v", QUOTES);
    expect(usdc.decimals).toBe(6);
    expect(usdc.tokenProgram).toBe("token2022");
    expect(() => quoteForMint("cGfHiC6Kgg3FpFZvgwGcswsCRtp4aBP2fzuXRQAtagc", QUOTES)).toThrow(/whitelist/);
  });
});

describe("exact pair approval and production endpoints", () => {
  it("approves the deposit amount and rejects an unlimited approval", () => {
    const data = exactPairApprove("0x1111111111111111111111111111111111111111", 10n);
    const decoded = decodeFunctionData({ abi: erc20Abi, data });
    expect(decoded.functionName).toBe("approve");
    expect(decoded.args[1]).toBe(10n);
    expect(() => exactPairApprove("0x1111111111111111111111111111111111111111", (1n << 256n) - 1n)).toThrow(/exact deposit/);
  });

  it("drops localhost endpoints when the build is production", () => {
    const config = readConfig({
      NODE_ENV: "production",
      NEXT_PUBLIC_TAMTRY_SOLANA_RPC_URL: "http://127.0.0.1:8899",
      NEXT_PUBLIC_TAMTRY_ROBINHOOD_RPC_URL: "https://localhost/rpc",
      NEXT_PUBLIC_TAMTRY_AUTH_URL: "https://rpc.example.invalid/v1",
    });
    expect(config.solanaRpc).toBeNull();
    expect(config.evm.robinhood.rpc).toBeNull();
    expect(config.evm.bsc.rpc).toBeNull();
    expect(config.authUrl).toBe("https://rpc.example.invalid/v1");
  });
});
