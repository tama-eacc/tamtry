import { PublicKey } from "@solana/web3.js";
import { Reader } from "@/lib/bytes";

export type PoolAccount = {
  creator: string;
  mint: string;
  quoteMint: string;
  coinVault: string;
  quoteVault: string;
  name: string;
  ticker: string;
  uri: string;
  supplyWhole: bigint;
  coinReserve: bigint;
  quoteReserve: bigint;
  protocolOwed: bigint;
  creatorOwed: bigint;
  holderOwed: bigint;
  buybackOwed: bigint;
  holderIndex: bigint;
  holderWeighted: bigint;
  holderUnallocated: bigint;
  createdAt: bigint;
  busy: number;
  bump: number;
};

export type HolderAccount = {
  owner: string;
  mint: string;
  balance: bigint;
  weightBps: bigint;
  holdSince: bigint;
  indexPaid: bigint;
  pending: bigint;
  bump: number;
};

function pubkey(reader: Reader): string | null {
  const raw = reader.bytes(32);
  if (!raw) return null;
  return new PublicKey(raw).toBase58();
}

/** Anchor account body, after the 8-byte discriminator. */
export function decodePool(data: Uint8Array): PoolAccount | null {
  const body = data.length > 8 ? data.slice(8) : data;
  const reader = new Reader(body);
  const creator = pubkey(reader);
  const mint = pubkey(reader);
  const quoteMint = pubkey(reader);
  const coinVault = pubkey(reader);
  const quoteVault = pubkey(reader);
  const name = reader.string();
  const ticker = reader.string();
  const uri = reader.string();
  const supplyWhole = reader.u64();
  const coinReserve = reader.u64();
  const quoteReserve = reader.u64();
  const protocolOwed = reader.u64();
  const creatorOwed = reader.u64();
  const holderOwed = reader.u64();
  const buybackOwed = reader.u64();
  const holderIndex = reader.u128();
  const holderWeighted = reader.u128();
  const holderUnallocated = reader.u64();
  const createdAt = reader.i64();
  const busy = reader.u8();
  const bump = reader.u8();
  if (
    !creator || !mint || !quoteMint || !coinVault || !quoteVault || name === null || ticker === null || uri === null ||
    supplyWhole === null || coinReserve === null || quoteReserve === null || protocolOwed === null ||
    creatorOwed === null || holderOwed === null || buybackOwed === null || holderIndex === null ||
    holderWeighted === null || holderUnallocated === null || createdAt === null || busy === null || bump === null
  ) {
    return null;
  }
  return {
    creator, mint, quoteMint, coinVault, quoteVault, name, ticker, uri,
    supplyWhole, coinReserve, quoteReserve, protocolOwed, creatorOwed, holderOwed, buybackOwed,
    holderIndex, holderWeighted, holderUnallocated, createdAt, busy, bump,
  };
}

export function decodeHolder(data: Uint8Array): HolderAccount | null {
  const body = data.length > 8 ? data.slice(8) : data;
  const reader = new Reader(body);
  const owner = pubkey(reader);
  const mint = pubkey(reader);
  const balance = reader.u64();
  const weightBps = reader.u64();
  const holdSince = reader.i64();
  const indexPaid = reader.u128();
  const pending = reader.u64();
  const bump = reader.u8();
  if (!owner || !mint || balance === null || weightBps === null || holdSince === null || indexPaid === null || pending === null || bump === null) {
    return null;
  }
  return { owner, mint, balance, weightBps, holdSince, indexPaid, pending, bump };
}
