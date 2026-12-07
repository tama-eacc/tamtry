import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { bytesToHex, hexToBytes } from "@/lib/bytes";
import { commitmentHex, eip55, loginMessage, parseLoginMessage } from "@/lib/login";
import { authorizationHash, canonicalMessage, parseCanonicalMessage } from "@/lib/message";
import { metadataUriAllowed } from "@/lib/normalize";

describe("canonical authorization message", () => {
  it("matches the field order locked in tamtry-message", () => {
    const program = new Uint8Array(32).fill(7);
    const creator = new Uint8Array(32).fill(1);
    const coin = new Uint8Array(32).fill(2);
    const pair = new Uint8Array(32).fill(3);
    const nonce = new Uint8Array(32).fill(9);
    const msg = canonicalMessage({
      chainId: "solana-localnet",
      program,
      creator,
      coin,
      pair,
      name: "doge",
      ticker: "DOGE",
      uri: "https://launch.example.invalid/m",
      supplyWhole: 1_000_000n,
      pairDeposit: 50n,
      expiry: 99n,
      nonce,
    });
    expect(new TextDecoder().decode(msg.slice(0, 16))).toBe("Tamtry Launchpad");
    expect(msg[16]).toBe(0);
    expect(msg[17]).toBe(2);
    expect(msg[18]).toBe(15);
    expect(msg[19]).toBe(0);
    expect(new TextDecoder().decode(msg.slice(20, 35))).toBe("solana-localnet");
    let at = 35;
    expect(bytesToHex(msg.slice(at, at + 32))).toBe(bytesToHex(program));
    at += 32 * 4;
    expect(msg[at]).toBe(4);
    expect(msg[at + 1]).toBe(0);
    at += 2;
    expect(new TextDecoder().decode(msg.slice(at, at + 4))).toBe("doge");
    at += 4;
    expect(new TextDecoder().decode(msg.slice(at + 2, at + 6))).toBe("DOGE");
    const parsed = parseCanonicalMessage(msg);
    expect(parsed?.name).toBe("doge");
    expect(parsed?.ticker).toBe("DOGE");
    expect(parsed?.supplyWhole).toBe(1_000_000n);
    expect(parsed?.pairDeposit).toBe(50n);
    expect(parsed?.expiry).toBe(99n);
    expect(parsed && bytesToHex(parsed.nonce)).toBe(bytesToHex(nonce));
  });

  it("changes the bytes when the chain id is 4663", () => {
    const zeros = new Uint8Array(32);
    const sol = canonicalMessage({
      chainId: "solana-localnet", program: zeros, creator: zeros, coin: zeros, pair: zeros,
      name: "a", ticker: "A", uri: "ipfs://cid", supplyWhole: 1n, pairDeposit: 1n, expiry: 1n, nonce: zeros,
    });
    const rh = canonicalMessage({
      chainId: "4663", program: zeros, creator: zeros, coin: zeros, pair: zeros,
      name: "a", ticker: "A", uri: "ipfs://cid", supplyWhole: 1n, pairDeposit: 1n, expiry: 1n, nonce: zeros,
    });
    expect(bytesToHex(sol)).not.toBe(bytesToHex(rh));
    expect(new TextDecoder().decode(rh).includes("4663")).toBe(true);
    expect(parseCanonicalMessage(concatExtra(rh))).toBeNull();
  });

  it("matches the shared authorization hash vectors", () => {
    const doc = JSON.parse(readFileSync(new URL("../../crates/tamtry-message/vectors.json", import.meta.url), "utf8")) as {
      cases: Array<{
        chain_id: "solana-mainnet" | "solana-devnet" | "solana-localnet" | "4663";
        metadata_uri: string;
        program_hex: string;
        creator_hex: string;
        coin_hex: string;
        pair_hex: string;
        stored_name: string;
        ticker: string;
        supply: number;
        deposit: number;
        expiry: number;
        nonce_hex: string;
        canonical_hex: string;
        payload_hex: string;
      }>;
    };
    for (const row of doc.cases) {
      const canonical = canonicalMessage({
        chainId: row.chain_id,
        program: hexToBytes(row.program_hex)!,
        creator: hexToBytes(row.creator_hex)!,
        coin: hexToBytes(row.coin_hex)!,
        pair: hexToBytes(row.pair_hex)!,
        name: row.stored_name,
        ticker: row.ticker,
        uri: row.metadata_uri,
        supplyWhole: BigInt(row.supply),
        pairDeposit: BigInt(row.deposit),
        expiry: BigInt(row.expiry),
        nonce: hexToBytes(row.nonce_hex)!,
      });
      expect(bytesToHex(canonical)).toBe(row.canonical_hex);
      expect(bytesToHex(authorizationHash(canonical))).toBe(row.payload_hex);
    }
  });

  it("matches the shared metadata URI rules and commitment", () => {
    const doc = JSON.parse(readFileSync(new URL("../../crates/tamtry-message/vectors.json", import.meta.url), "utf8")) as {
      metadata_uris: { allowed: string[]; rejected: string[] };
      commitment: {
        creator_hex: string;
        coin_hex: string;
        pair_hex: string;
        name: string;
        ticker: string;
        supply: number;
        deposit: number;
        metadata_uri: string;
        commitment_hex: string;
      };
    };
    for (const uri of doc.metadata_uris.allowed) expect(metadataUriAllowed(uri)).toBe(true);
    for (const uri of doc.metadata_uris.rejected) expect(metadataUriAllowed(uri)).toBe(false);
    const row = doc.commitment;
    expect(commitmentHex({
      chain: "solana",
      cluster: "localnet",
      creator: hexToBytes(row.creator_hex)!,
      coin: hexToBytes(row.coin_hex)!,
      pair: hexToBytes(row.pair_hex)!,
      name: row.name,
      ticker: row.ticker,
      supply: BigInt(row.supply),
      deposit: BigInt(row.deposit),
      metadataUri: row.metadata_uri,
    })).toBe(row.commitment_hex);
  });
});

function concatExtra(bytes: Uint8Array): Uint8Array {
  const out = new Uint8Array(bytes.length + 1);
  out.set(bytes);
  out[bytes.length] = 1;
  return out;
}

describe("creator login message", () => {
  it("matches the server statement and chain ids", () => {
    const message = loginMessage({
      chain: "solana",
      creatorDisplay: "Creator",
      domain: "launch.example.invalid",
      uri: "https://launch.example.invalid",
      nonceHex: "ab".repeat(32),
      issuedAt: "2026-11-13T00:00:00Z",
      expiration: "2026-11-13T00:05:00Z",
      commitment: "cd".repeat(32),
    });
    expect(message).toContain("sign in with your Solana account");
    expect(message).toContain("Chain ID: solana:mainnet");
    expect(message).toContain("urn:tamtry:launch:");
    expect(message.includes("\r")).toBe(false);
    expect(parseLoginMessage("launch.example.invalid", message)?.creatorDisplay).toBe("Creator");
    expect(parseLoginMessage("evil.example", message)).toBeNull();
  });

  it("uses eip155 login ids for new EVM chains and keeps Robinhood as 4663", () => {
    const shared = {
      creatorDisplay: "0x2222222222222222222222222222222222222222",
      domain: "launch.example.invalid",
      uri: "https://launch.example.invalid",
      nonceHex: "ab".repeat(32),
      issuedAt: "2026-11-13T00:00:00Z",
      expiration: "2026-11-13T00:05:00Z",
      commitment: "cd".repeat(32),
    };
    const bsc = loginMessage({ ...shared, chain: "bsc" });
    expect(bsc).toContain("Chain ID: eip155:56");
    expect(parseLoginMessage(shared.domain, bsc)?.chainId).toBe("eip155:56");
    expect(parseLoginMessage(shared.domain, bsc.replace("eip155:56", "56"))).toBeNull();
    const base = loginMessage({ ...shared, chain: "base" });
    expect(base).toContain("Chain ID: eip155:8453");
    expect(parseLoginMessage(shared.domain, base)?.chainId).toBe("eip155:8453");
    const robinhood = loginMessage({ ...shared, chain: "robinhood" });
    expect(robinhood).toContain("Chain ID: 4663");
    expect(parseLoginMessage(shared.domain, robinhood.replace("Chain ID: 4663", "Chain ID: eip155:4663"))).toBeNull();
    const bscCommitment = commitmentHex({
      chain: "bsc",
      cluster: "mainnet",
      creator: new Uint8Array(32).fill(1),
      coin: new Uint8Array(32).fill(2),
      pair: new Uint8Array(32).fill(3),
      name: "doge",
      ticker: "DOGE",
      supply: 1n,
      deposit: 10n,
      metadataUri: "ipfs://cid",
    });
    const baseCommitment = commitmentHex({
      chain: "base",
      cluster: "mainnet",
      creator: new Uint8Array(32).fill(1),
      coin: new Uint8Array(32).fill(2),
      pair: new Uint8Array(32).fill(3),
      name: "doge",
      ticker: "DOGE",
      supply: 1n,
      deposit: 10n,
      metadataUri: "ipfs://cid",
    });
    expect(bscCommitment).not.toBe(baseCommitment);
  });

  it("checksums the known EIP-55 vector", () => {
    const raw = "5aaeb6053f3e94c9b9a09f33669435e7ef1beaed";
    const addr = new Uint8Array(20);
    for (let i = 0; i < 20; i += 1) addr[i] = Number.parseInt(raw.slice(i * 2, i * 2 + 2), 16);
    expect(eip55(addr)).toBe("0x5aAeb6053F3E94C9b9A09f33669435E7Ef1BeAed");
  });

  it("binds the commitment to the chain and the name", () => {
    const base = {
      creator: new Uint8Array(32).fill(1),
      coin: new Uint8Array(32).fill(2),
      pair: new Uint8Array(32).fill(3),
      name: "doge",
      ticker: "DOGE",
      supply: 1_000_000n,
      deposit: 50n,
      cluster: "localnet" as const,
      metadataUri: "https://launch.example.invalid/m",
    };
    const sol = commitmentHex({ ...base, chain: "solana" });
    const rh = commitmentHex({ ...base, chain: "robinhood" });
    const other = commitmentHex({ ...base, chain: "solana", name: "doge " });
    const mainnet = commitmentHex({ ...base, chain: "solana", cluster: "mainnet" });
    expect(sol).not.toBe(mainnet);
    expect(sol).not.toBe(rh);
    expect(sol).not.toBe(other);
    expect(sol).toMatch(/^[0-9a-f]{64}$/);
  });
});
