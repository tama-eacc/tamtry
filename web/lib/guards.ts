import { PublicKey } from "@solana/web3.js";
import type { Address, Hex } from "viem";
import type { QuoteAsset } from "@/lib/config";
import { minOut, quoteBuy, quoteSell } from "@/lib/fees";
import { approveCall } from "@/lib/evm/calls";

/** Shown wherever the UI describes rules that are not yet live on a chain. */
export const DESIGN_GUARANTEE = "By design (spec), not yet deployed";

export const MAX_SLIPPAGE_BPS = 500;
export const SLIPPAGE_CONFIRM_BPS = 100;

export function solanaProgramGuard(configured: string | null, candidate: string): PublicKey {
  if (!configured || candidate !== configured) {
    throw new Error("Program id is not the configured Tamtry program.");
  }
  return new PublicKey(configured);
}

export function slippageBps(rawPercent: string, confirmedHigh: boolean): number {
  if (!/^\d+(\.\d+)?$/.test(rawPercent.trim())) {
    throw new Error("Slippage is not a number.");
  }
  const percent = Number(rawPercent);
  if (!Number.isFinite(percent) || percent < 0) throw new Error("Slippage is not a number.");
  const bps = Math.round(percent * 100);
  if (bps > MAX_SLIPPAGE_BPS) throw new Error("Slippage is capped at 5%.");
  if (bps > SLIPPAGE_CONFIRM_BPS && !confirmedHigh) {
    throw new Error("Slippage above 1% needs an explicit confirmation.");
  }
  return bps;
}

/** Null or zero minimums are not a swap. Callers must not substitute 0. */
export function requireMinOut(floor: bigint | null): bigint {
  if (floor === null || floor <= 0n) {
    throw new Error("Minimum out is missing. The swap was not built.");
  }
  return floor;
}

export function assertClientDeadline(minutesRaw: string, startedAtMs: number, now = Date.now()): number {
  if (!/^\d+$/.test(minutesRaw)) throw new Error("Deadline must be a whole number of minutes.");
  const minutes = Number(minutesRaw);
  if (minutes < 1 || minutes > 30) throw new Error("Deadline must be between 1 and 30 minutes.");
  const deadlineAt = startedAtMs + minutes * 60_000;
  if (now > deadlineAt) throw new Error("That deadline already passed. Set it again before signing.");
  return deadlineAt;
}

export function quoteForMint(mint: string, quotes: readonly QuoteAsset[]): QuoteAsset {
  const found = quotes.find((quote) => quote.address === mint || quote.address.toLowerCase() === mint.toLowerCase());
  if (!found) throw new Error("Pair asset is not on the configured whitelist.");
  return found;
}

/** Trading reads `factory.isCoin`. A coin's own `factory()` getter is not enough. */
export function assertFactoryRegistry(isCoin: boolean): void {
  if (isCoin !== true) throw new Error("This address is not in the Tamtry factory registry.");
}

export function prepareSwapQuote(args: {
  side: "buy" | "sell";
  coinReserve: bigint;
  quoteReserve: bigint;
  amountIn: bigint;
  slippagePercent: string;
  confirmedHigh: boolean;
}): bigint {
  const bps = slippageBps(args.slippagePercent, args.confirmedHigh);
  if (args.side === "buy") {
    const quoted = quoteBuy(args.coinReserve, args.quoteReserve, args.amountIn);
    if (!quoted) throw new Error("The pool cannot quote that amount.");
    return requireMinOut(minOut(quoted.coinOut, bps));
  }
  const quoted = quoteSell(args.coinReserve, args.quoteReserve, args.amountIn);
  if (!quoted) throw new Error("The pool cannot quote that amount.");
  return requireMinOut(minOut(quoted.quoteToUser, bps));
}

/** Approve the deposit and nothing more. Max-uint approvals are rejected. */
export function exactPairApprove(spender: Address, pairDeposit: bigint): Hex {
  if (pairDeposit <= 0n || pairDeposit >= 1n << 255n) {
    throw new Error("Approval must be the exact deposit.");
  }
  return approveCall(spender, pairDeposit);
}
