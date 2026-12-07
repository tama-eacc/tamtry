import bs58 from "bs58";
import { bytesToHex, hexToBytes } from "@/lib/bytes";
import { eip55 } from "@/lib/login";
import type { ChainId } from "@/lib/normalize";
import { coinSuffixOk } from "@/lib/normalize";

export type ParsedAddress = {
  wire: Uint8Array;
  canonical: string;
  loginDisplay: string;
};

export function parseAddress(chain: ChainId, raw: string): ParsedAddress | null {
  if (!raw || raw.length > 128 || /[\s\u0000-\u001f]/.test(raw)) return null;
  return chain === "solana" ? parseSolana(raw) : parseRobinhood(raw);
}

function parseSolana(raw: string): ParsedAddress | null {
  let bytes: Uint8Array;
  try {
    bytes = bs58.decode(raw);
  } catch {
    return null;
  }
  if (bytes.length !== 32) return null;
  const canonical = bs58.encode(bytes);
  if (canonical !== raw) return null;
  return { wire: bytes, canonical, loginDisplay: canonical };
}

function parseRobinhood(raw: string): ParsedAddress | null {
  const body = raw.startsWith("0x") || raw.startsWith("0X") ? raw.slice(2) : raw;
  if (body.length !== 40 || !/^[0-9a-fA-F]+$/.test(body)) return null;
  const addr = hexToBytes(body);
  if (!addr || addr.length !== 20) return null;
  const wire = new Uint8Array(32);
  wire.set(addr, 12);
  const canonical = `0x${bytesToHex(addr)}`;
  return { wire, canonical, loginDisplay: eip55(addr) };
}

export function requireCoinSuffix(chain: ChainId, canonical: string): boolean {
  return coinSuffixOk(chain, canonical);
}

export const KNOWN_SOLANA_PROGRAMS = {
  system: "11111111111111111111111111111111",
  token: "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
  token2022: "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb",
  associatedToken: "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL",
  ed25519: "Ed25519SigVerify111111111111111111111111111",
  computeBudget: "ComputeBudget111111111111111111111111111111",
  instructions: "Sysvar1nstructions1111111111111111111111111",
  wsol: "So11111111111111111111111111111111111111112",
} as const;

export function allowedInstructionPrograms(tamtryProgram: string): ReadonlySet<string> {
  return new Set([
    tamtryProgram,
    KNOWN_SOLANA_PROGRAMS.system,
    KNOWN_SOLANA_PROGRAMS.token,
    KNOWN_SOLANA_PROGRAMS.token2022,
    KNOWN_SOLANA_PROGRAMS.associatedToken,
    KNOWN_SOLANA_PROGRAMS.ed25519,
    KNOWN_SOLANA_PROGRAMS.computeBudget,
  ]);
}
