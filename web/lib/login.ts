import { keccak_256 } from "@noble/hashes/sha3.js";
import { ascii, bytesToHex, concatBytes, u16le, u256be, u64le } from "@/lib/bytes";
import { evmLoginChainId, type ChainId } from "@/lib/normalize";

export const STATEMENT =
  "Authorize one Tamtry coin launch for the resource below. This signature is not a transaction.";

export type CommitmentInput = {
  chain: ChainId;
  cluster: "mainnet" | "devnet" | "localnet";
  creator: Uint8Array;
  coin: Uint8Array;
  pair: Uint8Array;
  name: string;
  ticker: string;
  supply: bigint;
  deposit: bigint;
  metadataUri: string;
};

export function commitmentHex(input: CommitmentInput): string {
  const chain = input.chain === "solana" ? `solana-${input.cluster}` : evmLoginChainId(input.chain);
  const digest = keccak_256(
    concatBytes([
      ascii("tamtry-launch-v2\0"),
      ascii(chain),
      exact32(input.creator),
      exact32(input.coin),
      exact32(input.pair),
      u16le(ascii(input.name).length),
      ascii(input.name),
      u16le(ascii(input.ticker).length),
      ascii(input.ticker),
      u64le(input.supply),
      input.chain === "solana" ? u64le(input.deposit) : u256be(input.deposit),
      u16le(ascii(input.metadataUri).length),
      ascii(input.metadataUri),
    ]),
  );
  return bytesToHex(digest);
}

function exact32(bytes: Uint8Array): Uint8Array {
  if (bytes.length !== 32) throw new Error("address");
  return bytes;
}

export function loginMessage(opts: {
  chain: ChainId;
  creatorDisplay: string;
  domain: string;
  uri: string;
  nonceHex: string;
  issuedAt: string;
  expiration: string;
  commitment: string;
  solanaChainId?: "solana:mainnet" | "solana:devnet" | "solana:localnet";
}): string {
  const kind = opts.chain === "solana" ? "Solana" : "Ethereum";
  const chainId = opts.chain === "solana" ? opts.solanaChainId ?? "solana:mainnet" : evmLoginChainId(opts.chain);
  return `${opts.domain} wants you to sign in with your ${kind} account:\n${opts.creatorDisplay}\n\n${STATEMENT}\n\nURI: ${opts.uri}\nVersion: 1\nChain ID: ${chainId}\nNonce: ${opts.nonceHex}\nIssued At: ${opts.issuedAt}\nExpiration Time: ${opts.expiration}\nResources:\n- urn:tamtry:launch:${opts.commitment}`;
}

export type ParsedLogin = {
  kind: "Solana" | "Ethereum";
  creatorDisplay: string;
  uri: string;
  chainId: "solana:mainnet" | "solana:devnet" | "solana:localnet" | "4663" | "eip155:56" | "eip155:97" | "eip155:8453" | "eip155:84532";
  nonceHex: string;
  issuedAt: string;
  expiration: string;
  commitment: string;
};

export function parseLoginMessage(domain: string, message: string): ParsedLogin | null {
  if (message.includes("\r") || message.includes("\0") || message.length > 2048) return null;
  const prefix = `${domain} wants you to sign in with your `;
  if (!message.startsWith(prefix)) return null;
  const rest = message.slice(prefix.length);
  const kindEnd = rest.indexOf(" account:\n");
  if (kindEnd < 0) return null;
  const kind = rest.slice(0, kindEnd);
  if (kind !== "Solana" && kind !== "Ethereum") return null;
  const afterKind = rest.slice(kindEnd + " account:\n".length);
  const displayEnd = afterKind.indexOf("\n\n");
  if (displayEnd < 1) return null;
  const creatorDisplay = afterKind.slice(0, displayEnd);
  if (creatorDisplay.includes("\n") || creatorDisplay.includes(" ")) return null;
  const tail = afterKind.slice(displayEnd + 2);
  const expectedStart = `${STATEMENT}\n\nURI: `;
  if (!tail.startsWith(expectedStart)) return null;
  const afterUri = tail.slice(expectedStart.length);
  const lines = afterUri.split("\n");
  if (lines.length !== 8) return null;
  const uri = lines[0];
  if (!uri || uri.includes(" ")) return null;
  if (lines[1] !== "Version: 1") return null;
  const chainLine = lines[2] ?? "";
  const nonceLine = lines[3] ?? "";
  const issuedLine = lines[4] ?? "";
  const expLine = lines[5] ?? "";
  if (lines[6] !== "Resources:") return null;
  const resource = lines[7] ?? "";
  if (!chainLine.startsWith("Chain ID: ")) return null;
  const chainId = loginChainId(chainLine.slice("Chain ID: ".length));
  if (!chainId) return null;
  const solanaChain = chainId.startsWith("solana:");
  if ((kind === "Solana") !== solanaChain) return null;
  if (!nonceLine.startsWith("Nonce: ")) return null;
  const nonceHex = nonceLine.slice("Nonce: ".length);
  if (!/^[0-9a-f]{64}$/.test(nonceHex)) return null;
  if (!issuedLine.startsWith("Issued At: ") || !expLine.startsWith("Expiration Time: ")) return null;
  const issuedAt = issuedLine.slice("Issued At: ".length);
  const expiration = expLine.slice("Expiration Time: ".length);
  if (!isRfc3339(issuedAt) || !isRfc3339(expiration)) return null;
  if (!resource.startsWith("- urn:tamtry:launch:")) return null;
  const commitment = resource.slice("- urn:tamtry:launch:".length);
  if (!/^[0-9a-f]{64}$/.test(commitment)) return null;
  return { kind, creatorDisplay, uri, chainId, nonceHex, issuedAt, expiration, commitment };
}

function loginChainId(value: string): ParsedLogin["chainId"] | null {
  if (
    value === "solana:mainnet" || value === "solana:devnet" || value === "solana:localnet"
    || value === "4663" || value === "eip155:56" || value === "eip155:97"
    || value === "eip155:8453" || value === "eip155:84532"
  ) return value;
  return null;
}

function isRfc3339(value: string): boolean {
  if (!/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}Z$/.test(value)) return false;
  const time = Date.parse(value);
  return Number.isFinite(time);
}

export function eip55(addr: Uint8Array): string {
  if (addr.length !== 20) throw new Error("address");
  const lower = bytesToHex(addr);
  const hash = keccak_256(ascii(lower));
  let out = "0x";
  for (let i = 0; i < lower.length; i += 1) {
    const ch = lower[i] ?? "";
    const nibble = (i % 2 === 0 ? (hash[i >> 1] ?? 0) >> 4 : (hash[i >> 1] ?? 0) & 0x0f);
    out += /[a-f]/.test(ch) && nibble >= 8 ? ch.toUpperCase() : ch;
  }
  return out;
}
