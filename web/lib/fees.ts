/** Integer fee math copied from `programs/tamtry-solana/src/rules.rs`. */

const BPS = 10_000n;
const FEE = 300n;

export type FeeSplit = {
  protocol: bigint;
  creator: bigint;
  holder: bigint;
  buyback: bigint;
};

export function quoteFee(amount: bigint): bigint | null {
  if (amount < 0n) return null;
  return (amount * FEE) / BPS;
}

function share(fee: bigint, percent: bigint): bigint {
  return (fee * percent) / 100n;
}

export function splitFee(fee: bigint): FeeSplit | null {
  if (fee < 0n) return null;
  const protocol = share(fee, 20n);
  const creator = share(fee, 20n);
  const holder = share(fee, 30n);
  const buybackBase = share(fee, 30n);
  const used = protocol + creator + holder + buybackBase;
  return {
    protocol,
    creator,
    holder,
    buyback: buybackBase + (fee - used),
  };
}

export function splitSum(split: FeeSplit): bigint {
  return split.protocol + split.creator + split.holder + split.buyback;
}

function kHolds(oldA: bigint, oldB: bigint, newA: bigint, newB: bigint): boolean {
  return newA * newB >= oldA * oldB;
}

export function cpOut(reserveOut: bigint, reserveIn: bigint, amountIn: bigint): bigint | null {
  if (reserveOut < 0n || reserveIn < 0n || amountIn < 0n) return null;
  const denom = reserveIn + amountIn;
  if (denom === 0n) return null;
  let out = (reserveOut * amountIn) / denom;
  while (out > 0n) {
    const newOut = reserveOut - out;
    const newIn = reserveIn + amountIn;
    if (newOut < 0n) return null;
    if (kHolds(reserveOut, reserveIn, newOut, newIn)) return out;
    out -= 1n;
  }
  return null;
}

export type BuyQuote = {
  fee: bigint;
  quoteIntoPool: bigint;
  coinOut: bigint;
  split: FeeSplit;
};

export type SellQuote = {
  quoteGross: bigint;
  fee: bigint;
  quoteToUser: bigint;
  split: FeeSplit;
};

export function quoteBuy(coinReserve: bigint, quoteReserve: bigint, quoteIn: bigint): BuyQuote | null {
  if (coinReserve <= 0n || quoteReserve <= 0n || quoteIn <= 0n) return null;
  const fee = quoteFee(quoteIn);
  if (fee === null) return null;
  const net = quoteIn - fee;
  if (net <= 0n) return null;
  const coinOut = cpOut(coinReserve, quoteReserve, net);
  if (coinOut === null || coinOut <= 0n) return null;
  const split = splitFee(fee);
  if (!split) return null;
  const newCoin = coinReserve - coinOut;
  const newQuote = quoteReserve + net;
  if (!kHolds(coinReserve, quoteReserve, newCoin, newQuote)) return null;
  return { fee, quoteIntoPool: net, coinOut, split };
}

export function quoteSell(coinReserve: bigint, quoteReserve: bigint, coinIn: bigint): SellQuote | null {
  if (coinReserve <= 0n || quoteReserve <= 0n || coinIn <= 0n) return null;
  const quoteGross = cpOut(quoteReserve, coinReserve, coinIn);
  if (quoteGross === null) return null;
  const fee = quoteFee(quoteGross);
  if (fee === null) return null;
  const quoteToUser = quoteGross - fee;
  if (quoteToUser <= 0n) return null;
  const split = splitFee(fee);
  if (!split) return null;
  return { quoteGross, fee, quoteToUser, split };
}

export function minOut(amount: bigint, slippageBps: number): bigint | null {
  if (slippageBps < 0 || slippageBps > 5_000) return null;
  if (amount < 0n) return null;
  return (amount * BigInt(10_000 - slippageBps)) / 10_000n;
}

const HOUR = 3_600;
const MONTH = 30 * 24 * 3_600;
export const INDEX_PRECISION = 10n ** 18n;
export const WEIGHT_ONE_BPS = 10_000;
export const WEIGHT_TWO_BPS = 20_000;

export function holdWeightBps(heldSecs: number): number {
  if (!Number.isFinite(heldSecs) || heldSecs < HOUR) return WEIGHT_ONE_BPS;
  if (heldSecs >= MONTH) return WEIGHT_TWO_BPS;
  const span = MONTH - HOUR;
  return WEIGHT_ONE_BPS + Math.floor((WEIGHT_TWO_BPS - WEIGHT_ONE_BPS) * (heldSecs - HOUR) / span);
}

export function weightLabel(bps: number): string {
  const whole = Math.floor(bps / WEIGHT_ONE_BPS);
  const frac = Math.floor((bps % WEIGHT_ONE_BPS) / 100);
  if (frac === 0) return `${whole}×`;
  return `${whole}.${String(frac).padStart(2, "0").replace(/0$/, "")}×`;
}

export type HolderPosition = {
  balance: bigint;
  weightBps: bigint;
  indexPaid: bigint;
  pending: bigint;
};

export function pendingAccrual(holder: HolderPosition, index: bigint): bigint | null {
  if (holder.balance === 0n || holder.weightBps === 0n) return 0n;
  if (index < holder.indexPaid) return null;
  const delta = index - holder.indexPaid;
  const shares = holder.balance * holder.weightBps;
  return (delta * shares) / INDEX_PRECISION;
}

export function unclaimed(holder: HolderPosition, index: bigint): bigint | null {
  const accrued = pendingAccrual(holder, index);
  if (accrued === null) return null;
  return holder.pending + accrued;
}
