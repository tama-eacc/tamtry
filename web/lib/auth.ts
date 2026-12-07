import { verifyAsync as verifyEd25519 } from "@noble/ed25519";
import { recoverAddress, type Address, type Hex } from "viem";
import { bytesToHex, equalBytes, hexToBytes } from "@/lib/bytes";
import { eip712Digest } from "@/lib/evm/calls";
import { commitmentHex, loginMessage, parseLoginMessage } from "@/lib/login";
import { authorizationHash, canonicalMessage, chainAuthId, parseCanonicalMessage, uriHash, type SolanaAuthChainId } from "@/lib/message";
import { evmNumericId, identityIsStoredForm, isEvmChain, SIGNATURE_TTL_SECS, type ChainId, type EvmChainId } from "@/lib/normalize";
import type { ParsedAddress } from "@/lib/address";

export type LaunchFields = {
  chain: ChainId;
  creator: ParsedAddress;
  coin: ParsedAddress;
  pair: ParsedAddress;
  name: string;
  ticker: string;
  supply: bigint;
  deposit: bigint;
  solanaCluster: "mainnet" | "devnet" | "localnet";
  program: Uint8Array;
  domain: string;
  /** Site URI in the SIWS / EIP-4361 challenge. */
  uri: string;
  /** Metadata URI bound into the operator authorization. */
  metadataUri: string;
};

export function expectedCommitment(fields: LaunchFields): string {
  return commitmentHex({
    chain: fields.chain,
    creator: fields.creator.wire,
    coin: fields.coin.wire,
    pair: fields.pair.wire,
    name: fields.name,
    ticker: fields.ticker,
    supply: fields.supply,
    deposit: fields.deposit,
    cluster: fields.solanaCluster,
    metadataUri: fields.metadataUri,
  });
}

export type ChallengeIssue = {
  nonce: string;
  message: string;
  expiresAt: number;
};

/** The server message must be the exact SIWS / EIP-4361 text for these fields. */
export function validateChallenge(fields: LaunchFields, issued: ChallengeIssue, nowSec: number): string | null {
  if (!identityIsStoredForm(fields.name, fields.ticker)) return "Identity is not in stored form.";
  if (!/^[0-9a-f]{64}$/.test(issued.nonce)) return "Challenge nonce is not 32 bytes.";
  const parsed = parseLoginMessage(fields.domain, issued.message);
  if (!parsed) return "Challenge text does not match the Tamtry login message.";
  if (parsed.uri !== fields.uri) return "Challenge URI does not match this site.";
  if (parsed.creatorDisplay !== fields.creator.loginDisplay) return "Challenge wallet does not match the connected wallet.";
  if (parsed.nonceHex !== issued.nonce) return "Challenge nonce does not match the message.";
  const commitment = expectedCommitment(fields);
  if (parsed.commitment !== commitment) return "Challenge is bound to different launch fields.";
  const rebuilt = loginMessage({
    chain: fields.chain,
    creatorDisplay: fields.creator.loginDisplay,
    domain: fields.domain,
    uri: fields.uri,
    solanaChainId: `solana:${fields.solanaCluster}`,
    nonceHex: issued.nonce,
    issuedAt: parsed.issuedAt,
    expiration: parsed.expiration,
    commitment,
  });
  if (rebuilt !== issued.message) return "Challenge text was rewritten.";
  const issuedAt = Date.parse(parsed.issuedAt) / 1000;
  const expiration = Date.parse(parsed.expiration) / 1000;
  if (!Number.isFinite(issuedAt) || !Number.isFinite(expiration)) return "Challenge time is not readable.";
  if (expiration <= issuedAt || expiration - issuedAt > 300) return "Challenge lifetime is not 5 minutes or less.";
  if (expiration < nowSec - 30) return "Challenge has expired.";
  if (issued.expiresAt !== expiration) return "Challenge expiry does not match the message.";
  const expectedKind = fields.chain === "solana" ? "Solana" : "Ethereum";
  if (parsed.kind !== expectedKind) return "Challenge chain does not match.";
  return null;
}

export type SolanaAuthorization = {
  chain: "solana";
  name: string;
  ticker: string;
  expiry: number;
  nonceHex: string;
  messageHex: string;
  signatureHex: string;
  operatorPubkeyHex: string;
};

export type EvmAuthorization = {
  chain: EvmChainId;
  scheme: "eip712-secp256k1";
  name: string;
  ticker: string;
  expiry: number;
  nonceHex: string;
  signatureHex: string;
  operator: string;
  digestHex: string;
  factory: string;
  creator: string;
  coin: string;
  pairAsset: string;
  supply: bigint;
  pairDeposit: bigint;
  nonce: string;
};

export type Authorization = SolanaAuthorization | EvmAuthorization;

const SOLANA_KEYS = ["chain", "name", "ticker", "expiry", "nonce_hex", "message_hex", "signature_hex", "operator_pubkey_hex"];
const ROBINHOOD_KEYS = [
  "chain", "scheme", "name", "ticker", "expiry", "nonce_hex", "signature_hex", "operator",
  "digest_hex", "factory", "creator", "coin", "pair_asset", "supply", "pair_deposit", "nonce",
];

export function parseAuthorization(value: unknown): Authorization | null {
  if (!value || typeof value !== "object") return null;
  const row = value as Record<string, unknown>;
  if (row.chain === "solana") return parseSolanaAuthorization(row);
  if (typeof row.chain === "string" && isEvmChain(row.chain)) return parseEvmAuthorization(row, row.chain);
  return null;
}

function exactKeys(row: Record<string, unknown>, keys: string[]): boolean {
  const present = Object.keys(row);
  if (present.length !== keys.length) return false;
  return keys.every((key) => present.includes(key));
}

function parseSolanaAuthorization(row: Record<string, unknown>): SolanaAuthorization | null {
  if (!exactKeys(row, SOLANA_KEYS)) return null;
  if (typeof row.name !== "string" || typeof row.ticker !== "string") return null;
  if (typeof row.nonce_hex !== "string" || typeof row.message_hex !== "string") return null;
  if (typeof row.signature_hex !== "string" || typeof row.operator_pubkey_hex !== "string") return null;
  if (typeof row.expiry !== "number" || !Number.isInteger(row.expiry)) return null;
  return {
    chain: "solana",
    name: row.name,
    ticker: row.ticker,
    expiry: row.expiry,
    nonceHex: row.nonce_hex,
    messageHex: row.message_hex,
    signatureHex: row.signature_hex,
    operatorPubkeyHex: row.operator_pubkey_hex,
  };
}

function parseEvmAuthorization(row: Record<string, unknown>, chain: EvmChainId): EvmAuthorization | null {
  if (!exactKeys(row, ROBINHOOD_KEYS)) return null;
  if (row.scheme !== "eip712-secp256k1") return null;
  if (typeof row.name !== "string" || typeof row.ticker !== "string") return null;
  if (typeof row.nonce_hex !== "string" || typeof row.signature_hex !== "string") return null;
  if (typeof row.operator !== "string" || typeof row.digest_hex !== "string") return null;
  if (typeof row.factory !== "string" || typeof row.creator !== "string" || typeof row.coin !== "string") return null;
  if (typeof row.pair_asset !== "string" || typeof row.pair_deposit !== "string" || typeof row.nonce !== "string") return null;
  if (typeof row.expiry !== "number" || !Number.isInteger(row.expiry)) return null;
  if (typeof row.supply !== "number" || !Number.isInteger(row.supply) || row.supply < 0) return null;
  if (!/^[0-9]+$/.test(row.pair_deposit) || (row.pair_deposit.length > 1 && row.pair_deposit.startsWith("0"))) return null;
  return {
    chain,
    scheme: "eip712-secp256k1",
    name: row.name,
    ticker: row.ticker,
    expiry: row.expiry,
    nonceHex: row.nonce_hex,
    signatureHex: row.signature_hex,
    operator: row.operator,
    digestHex: row.digest_hex,
    factory: row.factory,
    creator: row.creator,
    coin: row.coin,
    pairAsset: row.pair_asset,
    supply: BigInt(row.supply),
    pairDeposit: BigInt(row.pair_deposit),
    nonce: row.nonce,
  };
}

/**
 * Rebuild the canonical message from what the user typed and the configured
 * program. The server's message_hex must equal those bytes. Program ids,
 * addresses, and amounts from the JSON are not trusted on their own.
 */
export async function validateAuthorization(
  fields: LaunchFields,
  auth: Authorization,
  operatorHex: string,
  nowSec: number,
): Promise<string | null> {
  if (auth.chain !== fields.chain) return "Authorization chain does not match.";
  if (isEvmAuthorization(auth)) return validateEvm(fields, auth, operatorHex, nowSec);
  return validateSolana(fields, auth, operatorHex, nowSec);
}

function isEvmAuthorization(auth: Authorization): auth is EvmAuthorization {
  return isEvmChain(auth.chain);
}

const SECP256K1_HALF_N = 0x7fffffffffffffffffffffffffffffff5d576e7357a4501ddfe92f46681b20a0n;

async function validateEvm(
  fields: LaunchFields,
  auth: EvmAuthorization,
  operatorHex: string,
  nowSec: number,
): Promise<string | null> {
  if (auth.name !== fields.name || auth.ticker !== fields.ticker) return "Authorization name does not match.";
  if (!/^[0-9a-f]{64}$/.test(auth.nonceHex)) return "Authorization nonce is not 32 bytes.";
  if (!/^0x[0-9a-f]{40}$/.test(auth.operator) || auth.operator !== operatorHex.toLowerCase()) {
    return "Operator key does not match the configured key.";
  }
  if (!auth.coin.endsWith("7a6c")) return "Coin suffix is not 7a6c.";
  const nonce = hexToBytes(auth.nonceHex);
  const signature = hexToBytes(auth.signatureHex);
  if (!nonce || nonce.length !== 32 || !signature || signature.length !== 65) {
    return "Authorization bytes are not well formed.";
  }
  if (bytesToHex(signature) !== auth.signatureHex) return "Signature hex is not canonical.";
  const v = signature[64];
  if (v !== 27 && v !== 28) return "Operator signature recovery id is not 27 or 28.";
  let s = 0n;
  for (let i = 32; i < 64; i += 1) s = (s << 8n) | BigInt(signature[i] ?? 0);
  if (s < 1n || s > SECP256K1_HALF_N) return "Operator signature is not low-s.";
  if (auth.expiry <= nowSec || auth.expiry > nowSec + SIGNATURE_TTL_SECS) {
    return "Authorization is outside the 10-minute window.";
  }
  const factory = evmAddress(fields.program);
  const creator = fields.creator.canonical;
  const coin = fields.coin.canonical;
  const pair = fields.pair.canonical;
  if (!factory || !creator.startsWith("0x") || !coin.startsWith("0x") || !pair.startsWith("0x")) {
    return "Authorization bytes are not well formed.";
  }
  if (auth.factory !== factory || auth.creator !== creator || auth.coin !== coin || auth.pairAsset !== pair) {
    return "Authorization addresses do not match what you entered.";
  }
  if (auth.supply !== fields.supply || auth.pairDeposit !== fields.deposit) {
    return "Authorization amounts do not match what you entered.";
  }
  if (auth.nonce !== `0x${auth.nonceHex}`) return "Authorization nonce does not match.";
  // Hash the metadata URI the user typed. The launch response does not carry one.
  if (!isEvmChain(fields.chain) || fields.chain !== auth.chain) return "Authorization chain does not match.";
  const digest = eip712Digest({
    chainId: evmNumericId(fields.chain),
    factory: factory as Address,
    creator: creator as Address,
    coin: coin as Address,
    pairAsset: pair as Address,
    name: fields.name,
    ticker: fields.ticker,
    uri: fields.metadataUri,
    supply: fields.supply,
    pairDeposit: fields.deposit,
    expiry: BigInt(auth.expiry),
    nonce: `0x${auth.nonceHex}` as Hex,
  });
  if (digest.toLowerCase() !== `0x${auth.digestHex}`) return "Authorization digest does not match what you entered.";
  let recovered: Address;
  try {
    recovered = await recoverAddress({ hash: digest, signature: `0x${auth.signatureHex}` as Hex });
  } catch {
    return "Operator signature does not verify.";
  }
  if (recovered.toLowerCase() !== auth.operator) return "Operator signature does not verify.";
  return null;
}

function evmAddress(wire: Uint8Array): string | null {
  if (wire.length !== 32) return null;
  for (let i = 0; i < 12; i += 1) if (wire[i] !== 0) return null;
  return `0x${bytesToHex(wire.slice(12))}`;
}

async function validateSolana(
  fields: LaunchFields,
  auth: SolanaAuthorization,
  operatorHex: string,
  nowSec: number,
): Promise<string | null> {
  if (auth.name !== fields.name || auth.ticker !== fields.ticker) return "Authorization name does not match.";
  if (!/^[0-9a-f]{64}$/.test(auth.nonceHex)) return "Authorization nonce is not 32 bytes.";
  if (auth.operatorPubkeyHex.toLowerCase() !== operatorHex.toLowerCase()) {
    return "Operator key does not match the configured key.";
  }
  const nonce = hexToBytes(auth.nonceHex);
  const message = hexToBytes(auth.messageHex);
  const signature = hexToBytes(auth.signatureHex);
  const operator = hexToBytes(operatorHex);
  if (!nonce || nonce.length !== 32 || !message || !signature || !operator || operator.length !== 32) {
    return "Authorization bytes are not well formed.";
  }
  if (signature.length !== 64) return "Operator signature is not an ed25519 signature.";
  const expected = canonicalMessage({
    chainId: chainAuthId(fields.chain, fields.solanaCluster),
    program: fields.program,
    creator: fields.creator.wire,
    coin: fields.coin.wire,
    pair: fields.pair.wire,
    name: fields.name,
    ticker: fields.ticker,
    uri: fields.metadataUri,
    supplyWhole: fields.supply,
    pairDeposit: fields.deposit,
    expiry: BigInt(auth.expiry),
    nonce,
  });
  if (!equalBytes(expected, message)) return "Authorization message does not match what you entered.";
  const parsed = parseCanonicalMessage(message);
  if (!parsed) return "Authorization message does not parse.";
  if (!equalBytes(parsed.program, fields.program)) return "Authorization program is not the configured program.";
  if (!equalBytes(parsed.uriHash, uriHash(fields.metadataUri))) return "Authorization URI does not match.";
  if (fields.chain === "solana" && parsed.chainId !== (`solana-${fields.solanaCluster}` as SolanaAuthChainId)) {
    return "Authorization chain does not match this cluster.";
  }
  if (parsed.expiry !== BigInt(auth.expiry)) return "Authorization expiry does not match.";
  if (parsed.expiry <= BigInt(nowSec) || parsed.expiry > BigInt(nowSec) + BigInt(SIGNATURE_TTL_SECS)) {
    return "Authorization is outside the 10-minute window.";
  }
  const payload = authorizationHash(message);
  const ok = await verifyEd25519(signature, payload, operator);
  if (!ok) return "Operator signature does not verify.";
  if (bytesToHex(signature) !== auth.signatureHex.toLowerCase().replace(/^0x/, "")) {
    return "Signature hex is not canonical.";
  }
  return null;
}
