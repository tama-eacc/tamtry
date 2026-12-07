import { sha256 } from "@noble/hashes/sha2.js";
import { ascii, concatBytes, i64le, Reader, u16le, u64le } from "@/lib/bytes";
import { evmLoginChainId, type ChainId } from "@/lib/normalize";

export const DOMAIN = "Tamtry Launchpad";
export const MESSAGE_VERSION = 2;

/** Prepended to the canonical preimage before SHA-256. A 0 byte follows it. */
export const AUTHORIZATION_HASH_PREFIX = "Tamtry Launchpad authorization-hash v2";

export type SolanaAuthChainId = "solana-mainnet" | "solana-devnet" | "solana-localnet";
export type EvmAuthChainId = "4663" | "eip155:56" | "eip155:97" | "eip155:8453" | "eip155:84532";
export type AuthChainId = SolanaAuthChainId | EvmAuthChainId;

export type CanonicalFields = {
  chainId: AuthChainId;
  /** Metadata URI. Its SHA-256 is written into the preimage. */
  uri: string;
  program: Uint8Array;
  creator: Uint8Array;
  coin: Uint8Array;
  pair: Uint8Array;
  name: string;
  ticker: string;
  supplyWhole: bigint;
  pairDeposit: bigint;
  expiry: bigint;
  nonce: Uint8Array;
};

export function isAuthChainId(value: string): value is AuthChainId {
  return value === "solana-mainnet"
    || value === "solana-devnet"
    || value === "solana-localnet"
    || value === "4663"
    || value === "eip155:56"
    || value === "eip155:97"
    || value === "eip155:8453"
    || value === "eip155:84532";
}

export function chainAuthId(chain: ChainId, cluster: "mainnet" | "devnet" | "localnet"): AuthChainId {
  if (chain === "solana") return `solana-${cluster}`;
  return evmLoginChainId(chain);
}

export function uriHash(uri: string): Uint8Array {
  return sha256(ascii(uri));
}

/** Byte layout of `tamtry_message::canonical_message`. */
export function canonicalMessage(fields: CanonicalFields): Uint8Array {
  const name = ascii(fields.name);
  const ticker = ascii(fields.ticker);
  const chain = ascii(fields.chainId);
  return concatBytes([
    ascii(DOMAIN),
    Uint8Array.of(0, MESSAGE_VERSION),
    u16le(chain.length),
    chain,
    exact32(fields.program),
    exact32(fields.creator),
    exact32(fields.coin),
    exact32(fields.pair),
    u16le(name.length),
    name,
    u16le(ticker.length),
    ticker,
    uriHash(fields.uri),
    u64le(fields.supplyWhole),
    u64le(fields.pairDeposit),
    i64le(fields.expiry),
    exact32(fields.nonce),
  ]);
}

/** 32-byte payload the operator signs. Not the canonical preimage. */
export function authorizationHash(canonical: Uint8Array): Uint8Array {
  return sha256(concatBytes([ascii(AUTHORIZATION_HASH_PREFIX), Uint8Array.of(0), canonical]));
}

function exact32(bytes: Uint8Array): Uint8Array {
  if (bytes.length !== 32) throw new Error("address");
  return bytes;
}

export type ParsedCanonical = Omit<CanonicalFields, "uri"> & { uriHash: Uint8Array };

export function parseCanonicalMessage(data: Uint8Array): ParsedCanonical | null {
  const reader = new Reader(data);
  const domain = reader.bytes(DOMAIN.length);
  if (!domain || new TextDecoder().decode(domain) !== DOMAIN) return null;
  if (reader.u8() !== 0) return null;
  if (reader.u8() !== MESSAGE_VERSION) return null;
  const chainLen = reader.u16();
  if (chainLen === null || chainLen > 16) return null;
  const chainRaw = reader.bytes(chainLen);
  if (!chainRaw) return null;
  const chainId = new TextDecoder().decode(chainRaw);
  if (!isAuthChainId(chainId)) return null;
  const program = reader.bytes(32);
  const creator = reader.bytes(32);
  const coin = reader.bytes(32);
  const pair = reader.bytes(32);
  if (!program || !creator || !coin || !pair) return null;
  const nameLen = reader.u16();
  if (nameLen === null || nameLen > 32) return null;
  const nameRaw = reader.bytes(nameLen);
  const tickerLen = reader.u16();
  if (tickerLen === null || tickerLen > 10 || !nameRaw) return null;
  const tickerRaw = reader.bytes(tickerLen);
  const uriDigest = reader.bytes(32);
  const supplyWhole = reader.u64();
  const pairDeposit = reader.u64();
  const expiry = reader.i64();
  const nonce = reader.bytes(32);
  if (!tickerRaw || !uriDigest || supplyWhole === null || pairDeposit === null || expiry === null || !nonce) return null;
  if (!reader.done) return null;
  return {
    chainId,
    uriHash: uriDigest,
    program,
    creator,
    coin,
    pair,
    name: new TextDecoder().decode(nameRaw),
    ticker: new TextDecoder().decode(tickerRaw),
    supplyWhole,
    pairDeposit,
    expiry,
    nonce,
  };
}
