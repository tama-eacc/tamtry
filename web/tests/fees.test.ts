import { describe, expect, it } from "vitest";
import {
  holdWeightBps,
  quoteBuy,
  quoteFee,
  quoteSell,
  splitFee,
  splitSum,
  unclaimed,
  INDEX_PRECISION,
} from "@/lib/fees";

describe("fees", () => {
  it("takes 3 percent and puts rounding dust on buyback", () => {
    for (const quote of [1n, 99n, 100n, 333n, 10_000n, 1_000_000_000n]) {
      const fee = quoteFee(quote);
      expect(fee).toBe((quote * 300n) / 10_000n);
      const split = splitFee(fee!);
      expect(splitSum(split!)).toBe(fee);
      expect(split!.protocol).toBe((fee! * 20n) / 100n);
      expect(split!.creator).toBe((fee! * 20n) / 100n);
      expect(split!.holder).toBe((fee! * 30n) / 100n);
    }
    expect(splitFee(1n)).toEqual({ protocol: 0n, creator: 0n, holder: 0n, buyback: 1n });
    expect(splitFee(7n)).toEqual({ protocol: 1n, creator: 1n, holder: 2n, buyback: 3n });
    expect(splitFee(33n)).toEqual({ protocol: 6n, creator: 6n, holder: 9n, buyback: 12n });
  });

  it("keeps launchpad, dev, and holders at or under 40 percent", () => {
    for (const fee of [1n, 2n, 3n, 7n, 33n, 99n, 100n, 101n, 1_000_000_000n]) {
      const split = splitFee(fee)!;
      expect(splitSum(split)).toBe(fee);
      expect(split.protocol * 100n <= fee * 40n).toBe(true);
      expect(split.creator * 100n <= fee * 40n).toBe(true);
      expect(split.holder * 100n <= fee * 40n).toBe(true);
    }
  });

  it("prices a buy on the 97 percent that enters the pool", () => {
    const buy = quoteBuy(1_000_000n * 1_000_000n, 1_000_000_000n, 1_000_000n);
    expect(buy).not.toBeNull();
    expect(buy!.fee).toBe(30_000n);
    expect(buy!.quoteIntoPool).toBe(970_000n);
    expect(buy!.coinOut > 0n).toBe(true);
    const sell = quoteSell(1_000_000n * 1_000_000n, 1_000_000_000n, buy!.coinOut);
    expect(sell!.quoteToUser < 1_000_000n).toBe(true);
    expect(splitSum(sell!.split)).toBe(sell!.fee);
  });

  it("ramps hold weight from 1x to 2x", () => {
    expect(holdWeightBps(0)).toBe(10_000);
    expect(holdWeightBps(3599)).toBe(10_000);
    expect(holdWeightBps(3600)).toBe(10_000);
    expect(holdWeightBps(30 * 24 * 3600)).toBe(20_000);
    const mid = holdWeightBps(3600 + Math.floor((30 * 24 * 3600 - 3600) / 2));
    expect(mid).toBeGreaterThan(10_000);
    expect(mid).toBeLessThan(20_000);
  });

  it("accrues holder quote from the index and rounds down", () => {
    const owed = unclaimed(
      { balance: 2n, weightBps: 10_000n, indexPaid: 0n, pending: 5n },
      INDEX_PRECISION,
    );
    expect(owed).toBe(5n + (INDEX_PRECISION * 2n * 10_000n) / INDEX_PRECISION);
    expect(unclaimed({ balance: 0n, weightBps: 10_000n, indexPaid: 0n, pending: 4n }, 99n)).toBe(4n);
  });
});
