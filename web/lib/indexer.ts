import { parseAddress } from "@/lib/address";
import { isEvmChain, normalizeName, normalizeTicker, type ChainId, type EvmChainId } from "@/lib/normalize";

export type ListedCoin = {
  chain: ChainId;
  address: string;
  name: string;
  ticker: string;
  demo: boolean;
};

const DEMO: ListedCoin[] = [
  { chain: "solana", address: "demo-crane", name: "paper crane", ticker: "CRANE", demo: true },
  { chain: "solana", address: "demo-night", name: "night market", ticker: "NIGHT", demo: true },
  { chain: "robinhood", address: "0x0000000000000000000000000000000000007a6c", name: "halftone", ticker: "HALO", demo: true },
];

export function demoCoins(enabled: boolean): ListedCoin[] {
  return enabled ? DEMO : [];
}

export function parseIndexerPayload(value: unknown): ListedCoin[] {
  if (!value || typeof value !== "object") return [];
  const coins = (value as { coins?: unknown }).coins;
  if (!Array.isArray(coins)) return [];
  const out: ListedCoin[] = [];
  for (const item of coins.slice(0, 24)) {
    if (!item || typeof item !== "object") continue;
    const row = item as Record<string, unknown>;
    if (row.chain !== "solana" && !(typeof row.chain === "string" && isEvmChain(row.chain))) continue;
    if (typeof row.address !== "string" || typeof row.name !== "string" || typeof row.ticker !== "string") continue;
    const chain = row.chain as ChainId;
    const name = normalizeName(row.name);
    const ticker = normalizeTicker(row.ticker);
    const address = parseAddress(chain, row.address);
    if (!name || !ticker || !address) continue;
    if (out.some((have) => have.chain === chain && have.address === address.canonical)) continue;
    out.push({ chain, address: address.canonical, name, ticker, demo: false });
  }
  return out;
}

export type CoinRoute = { chain: EvmChainId | null; address: string };

/** Legacy `/coin/<address>` has no chain. `/coin/<evm-chain>/<address>` names the factory to read. */
export function coinRoute(pathname: string): CoinRoute | null {
  const path = pathname.split("?")[0]?.split("#")[0] ?? "";
  const parts = path.split("/").filter(Boolean);
  if (parts[0] !== "coin") return null;
  if (parts.length === 2) {
    const address = parts[1];
    if (!address || address.length > 128) return null;
    return { chain: null, address };
  }
  const slug = parts[1];
  if (parts.length === 3 && slug && isEvmChain(slug)) {
    const address = parts[2];
    if (!address || address.length > 128) return null;
    return { chain: slug, address };
  }
  return null;
}

export function coinFromPath(pathname: string): string | null {
  return coinRoute(pathname)?.address ?? null;
}

export function coinHref(coin: { chain: ChainId; address: string }): string {
  if (coin.chain === "solana") return `/coin/${coin.address}/`;
  return `/coin/${coin.chain}/${coin.address}/`;
}
