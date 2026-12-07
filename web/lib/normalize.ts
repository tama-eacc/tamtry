/** Name and ticker rules from SPEC and `server/src/identity.rs`. */

export const MAX_RAW_NAME = 256;
export const MAX_NAME = 32;
export const MAX_TICKER = 10;
export const MIN_WHOLE_SUPPLY = 1_000_000n;
export const MAX_WHOLE_SUPPLY = 1_000_000_000_000n;
export const SOLANA_COIN_DECIMALS = 6;
export const ROBINHOOD_COIN_DECIMALS = 18;
export const FEE_BPS = 300n;
export const COOLDOWN_SECS = 3600;
/** Server issue window. The factory caps authorizations at 900 seconds and must not be given a looser client check. */
export const SIGNATURE_TTL_SECS = 600;

export type EvmChainId = "robinhood" | "bsc" | "bsc-testnet" | "base" | "base-sepolia";
export type ChainId = "solana" | EvmChainId;

export function isEvmChain(chain: string): chain is EvmChainId {
  return chain === "robinhood" || chain === "bsc" || chain === "bsc-testnet" || chain === "base" || chain === "base-sepolia";
}

/** Numeric EIP-155 id. Robinhood stays 4663. There is no default for other chains. */
export function evmNumericId(chain: EvmChainId): number {
  switch (chain) {
    case "robinhood":
      return 4663;
    case "bsc":
      return 56;
    case "bsc-testnet":
      return 97;
    case "base":
      return 8453;
    case "base-sepolia":
      return 84532;
  }
}

/** Login chain id. Robinhood is the decimal `4663`. Other EVM chains are `eip155:<id>`. */
export function evmLoginChainId(chain: EvmChainId): "4663" | "eip155:56" | "eip155:97" | "eip155:8453" | "eip155:84532" {
  switch (chain) {
    case "robinhood":
      return "4663";
    case "bsc":
      return "eip155:56";
    case "bsc-testnet":
      return "eip155:97";
    case "base":
      return "eip155:8453";
    case "base-sepolia":
      return "eip155:84532";
  }
}

export function nativeSymbol(chain: EvmChainId): "ETH" | "BNB" {
  return chain === "bsc" || chain === "bsc-testnet" ? "BNB" : "ETH";
}

export function normalizeName(raw: string): string | null {
  if (raw.length > MAX_RAW_NAME) return null;
  const trimmed = raw.trim();
  if (trimmed.length < 1 || trimmed.length > MAX_NAME) return null;
  for (let i = 0; i < trimmed.length; i += 1) {
    const code = trimmed.charCodeAt(i);
    if (code < 0x20 || code > 0x7e) return null;
  }
  return trimmed.toLowerCase();
}

export function normalizeTicker(raw: string): string | null {
  if (raw.length < 1 || raw.length > MAX_TICKER) return null;
  for (let i = 0; i < raw.length; i += 1) {
    const code = raw.charCodeAt(i);
    const digit = code >= 0x30 && code <= 0x39;
    const upper = code >= 0x41 && code <= 0x5a;
    const lower = code >= 0x61 && code <= 0x7a;
    if (!digit && !upper && !lower) return null;
  }
  return raw.toUpperCase();
}

export function identityIsStoredForm(name: string, ticker: string): boolean {
  return normalizeName(name) === name && normalizeTicker(ticker) === ticker;
}

export function validUri(uri: string): boolean {
  if (uri.length < 1 || uri.length > 200) return false;
  for (let i = 0; i < uri.length; i += 1) {
    const code = uri.charCodeAt(i);
    if (code < 0x20 || code > 0x7e) return false;
  }
  return true;
}

/** Metadata URI the chain accepts: https:// or ipfs://, no userinfo, no breakout characters. */
export function metadataUriAllowed(uri: string): boolean {
  if (uri.length < 1 || uri.length > 200) return false;
  const rest = uri.startsWith("https://")
    ? uri.slice("https://".length)
    : uri.startsWith("ipfs://")
      ? uri.slice("ipfs://".length)
      : null;
  if (!rest) return false;
  for (let i = 0; i < uri.length; i += 1) {
    const code = uri.charCodeAt(i);
    if (code < 0x21 || code > 0x7e) return false;
    if (code === 0x22 || code === 0x3c || code === 0x3e || code === 0x40 || code === 0x5c || code === 0x60) {
      return false;
    }
  }
  return true;
}

/** Metadata URI the chain accepts: https:// or ipfs://, printable ASCII. */
export function metadataUri(raw: string): string | null {
  const trimmed = raw.trim();
  if (!metadataUriAllowed(trimmed)) return null;
  if (trimmed.startsWith("ipfs://")) return trimmed;
  let url: URL;
  try {
    url = new URL(trimmed);
  } catch {
    return null;
  }
  if (url.protocol !== "https:") return null;
  if (url.username || url.password) return null;
  if (url.href !== trimmed) return null;
  return trimmed;
}

export function wholeSupply(raw: string): bigint | null {
  if (!/^[1-9][0-9]*$/.test(raw)) return null;
  let value: bigint;
  try {
    value = BigInt(raw);
  } catch {
    return null;
  }
  if (value < MIN_WHOLE_SUPPLY || value > MAX_WHOLE_SUPPLY) return null;
  return value;
}

export function parseUnits(raw: string, decimals: number): bigint | null {
  const trimmed = raw.trim();
  if (!/^\d+(\.\d+)?$/.test(trimmed)) return null;
  if (decimals < 0 || decimals > 18) return null;
  const [whole, frac = ""] = trimmed.split(".");
  if (whole === undefined || frac.length > decimals) return null;
  if (whole.length > 1 && whole.startsWith("0")) return null;
  const padded = `${whole}${frac.padEnd(decimals, "0")}`;
  if (padded.length > 60) return null;
  try {
    const value = BigInt(padded);
    if (value <= 0n) return null;
    return value;
  } catch {
    return null;
  }
}

export function formatUnits(value: bigint, decimals: number, maxFrac = 6): string {
  if (value < 0n || decimals < 0) return "0";
  const base = 10n ** BigInt(decimals);
  const whole = value / base;
  const frac = value % base;
  if (frac === 0n || maxFrac === 0) return whole.toString();
  const digits = frac.toString().padStart(decimals, "0").slice(0, maxFrac).replace(/0+$/, "");
  return digits ? `${whole}.${digits}` : whole.toString();
}

export function coinSuffixOk(chain: ChainId, address: string): boolean {
  if (!isEvmChain(chain)) return address.endsWith("tagc");
  const body = address.startsWith("0x") || address.startsWith("0X") ? address.slice(2) : address;
  return body.endsWith("7a6c");
}
