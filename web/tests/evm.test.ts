import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { parseAddress } from "@/lib/address";
import { validateAuthorization, type LaunchFields } from "@/lib/auth";
import { bytesToHex } from "@/lib/bytes";
import { chainReady, readConfig } from "@/lib/config";
import {
  CREATE_COIN_SELECTOR,
  crankCall,
  createCoinCall,
  eip712Digest,
  grindSalt,
  initCodeHash,
  launchTypeHash,
  openHolderCall,
  swapCall,
} from "@/lib/evm/calls";
import type { Address, Hex } from "viem";

const FACTORY = "0x1111111111111111111111111111111111111111" as const;
const CREATOR = "0x2222222222222222222222222222222222222222" as const;
const PAIR = "0x3333333333333333333333333333333333333333" as const;
const WETH = "0x4444444444444444444444444444444444444444" as const;
const MULTISIG = "0x5555555555555555555555555555555555555555" as const;

describe("robinhood calls", () => {
  it("locks the EIP-712 type string used by TamtryFactory", () => {
    expect(bytesToHex(hexToBytes(launchTypeHash))).toBe(
      "70f1574194c2c95e0d2737c6fc3503c28bcf30b2e56cae1d4418455c262dae32",
    );
    const vectors = JSON.parse(
      readFileSync(new URL("../../crates/tamtry-message/eip712-vectors.json", import.meta.url), "utf8"),
    ) as {
      launch_typehash: string;
      cases: Array<{
        id: string;
        chain_id?: number;
        verifying_contract: string;
        digest: string;
        pair_deposit: string;
        metadata_uri: string;
        other_uri: string;
      }>;
    };
    expect(bytesToHex(hexToBytes(launchTypeHash))).toBe(vectors.launch_typehash);
    const digests = new Set<string>();
    for (const row of vectors.cases) {
      const chainId = row.chain_id ?? 4663;
      const factory = `0x${row.verifying_contract}` as Address;
      const digest = eip712Digest({
        chainId,
        factory,
        creator: CREATOR,
        coin: "0x0000000000000000000000000000000000007a6c",
        pairAsset: PAIR,
        name: "doge",
        ticker: "DOGE",
        uri: row.metadata_uri,
        supply: 1_000_000n,
        pairDeposit: BigInt(row.pair_deposit),
        expiry: 99n,
        nonce: `0x${"11".repeat(32)}`,
      });
      expect(digest).toBe(`0x${row.digest}`);
      digests.add(digest);
      const other = eip712Digest({
        chainId,
        factory,
        creator: CREATOR,
        coin: "0x0000000000000000000000000000000000007a6c",
        pairAsset: PAIR,
        name: "doge",
        ticker: "DOGE",
        uri: row.other_uri,
        supply: 1_000_000n,
        pairDeposit: BigInt(row.pair_deposit),
        expiry: 99n,
        nonce: `0x${"11".repeat(32)}`,
      });
      expect(other).not.toBe(digest);
    }
    expect(digests.size).toBe(vectors.cases.length);
  });

  it("builds a different digest for chain 56, 8453, and 4663", () => {
    const shared = {
      factory: FACTORY,
      creator: CREATOR,
      coin: "0x0000000000000000000000000000000000007a6c" as Address,
      pairAsset: PAIR,
      name: "doge",
      ticker: "DOGE",
      uri: "https://launch.example.invalid/m",
      supply: 1_000_000n,
      pairDeposit: 10n,
      expiry: 99n,
      nonce: `0x${"11".repeat(32)}` as Hex,
    };
    const bsc = eip712Digest({ ...shared, chainId: 56 });
    const base = eip712Digest({ ...shared, chainId: 8453 });
    const robinhood = eip712Digest({ ...shared, chainId: 4663 });
    expect(bsc).not.toBe(base);
    expect(base).not.toBe(robinhood);
    expect(bsc).not.toBe(robinhood);
    const otherFactory = eip712Digest({ ...shared, chainId: 56, factory: "0x2222222222222222222222222222222222222222" });
    expect(otherFactory).not.toBe(bsc);
  });

  it("grinds a CREATE2 salt until the coin ends in 7a6c", () => {
    const hash = initCodeHash("0x60016001", {
      factory: FACTORY,
      creator: CREATOR,
      pair: PAIR,
      multisig: MULTISIG,
      name: "doge",
      ticker: "DOGE",
      uri: "https://launch.example.invalid/m",
      supplyWhole: 1_000_000n,
      pairDeposit: 10n,
    });
    const found = grindSalt(FACTORY, hash, 2_000, 129_000);
    expect(found).not.toBeNull();
    expect(found!.address.toLowerCase().endsWith("7a6c")).toBe(true);
    expect(found!.salt.startsWith("0x")).toBe(true);
  });

  it("encodes createCoin, swap, and openHolder against the factory ABI", () => {
    const call = createCoinCall(
      {
        name: "doge",
        ticker: "DOGE",
        uri: "https://launch.example.invalid/m",
        supplyWhole: 1_000_000n,
        pairDeposit: 10n,
        pairAsset: WETH,
        expiry: 99n,
        nonce: `0x${"22".repeat(32)}`,
        salt: `0x${"33".repeat(32)}`,
      },
      "0x11",
      WETH,
    );
    expect(call.data.startsWith(CREATE_COIN_SELECTOR)).toBe(true);
    expect(call.value).toBe(10n);
    const token = createCoinCall(
      {
        name: "doge",
        ticker: "DOGE",
        uri: "https://launch.example.invalid/m",
        supplyWhole: 1_000_000n,
        pairDeposit: 10n,
        pairAsset: PAIR,
        expiry: 99n,
        nonce: `0x${"22".repeat(32)}`,
        salt: `0x${"33".repeat(32)}`,
      },
      "0x11",
      WETH,
    );
    expect(token.value).toBe(0n);
    const swap = swapCall("buy", 5n, 1n, 1_700_000_000n);
    expect(swap.startsWith("0x")).toBe(true);
    const open = openHolderCall(CREATOR);
    expect(open.toLowerCase()).toContain(CREATOR.slice(2).toLowerCase());
    expect(crankCall(4n, 1n, 10n).length).toBeGreaterThan(10);
  });
});

describe("per-chain public config and authorization", () => {
  const bscQuotes = JSON.stringify([{
    symbol: "WBNB",
    address: "0x4444444444444444444444444444444444444444",
    decimals: 18,
    wrapNative: true,
  }]);
  const baseQuotes = JSON.stringify([{
    symbol: "USDC",
    address: "0x5555555555555555555555555555555555555555",
    decimals: 6,
  }]);

  it("keeps chainReady independent and hides testnets until configured", () => {
    const empty = readConfig({});
    expect(chainReady(empty, "bsc")).toBe(false);
    expect(chainReady(empty, "base")).toBe(false);
    expect(chainReady(empty, "robinhood")).toBe(false);
    expect(chainReady(empty, "solana")).toBe(false);
    expect(empty.evm.bsc.advertised).toBe(true);
    expect(empty.evm["bsc-testnet"].advertised).toBe(false);
    expect(empty.evm["base-sepolia"].advertised).toBe(false);
    expect(empty.evm.base.quotes).toEqual([]);

    const config = readConfig({
      NEXT_PUBLIC_TAMTRY_AUTH_URL: "https://auth.example.invalid",
      NEXT_PUBLIC_TAMTRY_BSC_RPC_URL: "https://rpc.example.invalid/bsc",
      NEXT_PUBLIC_TAMTRY_BSC_FACTORY_ADDRESS: "0x1111111111111111111111111111111111111111",
      NEXT_PUBLIC_TAMTRY_BSC_FEE_MULTISIG: "0x2222222222222222222222222222222222222222",
      NEXT_PUBLIC_TAMTRY_BSC_OPERATOR: "0x3333333333333333333333333333333333333333",
      NEXT_PUBLIC_TAMTRY_BSC_QUOTES: bscQuotes,
      NEXT_PUBLIC_TAMTRY_BASE_QUOTES: baseQuotes,
      NEXT_PUBLIC_TAMTRY_BSC_TESTNET_RPC_URL: "https://rpc.example.invalid/tbsc",
    });
    expect(chainReady(config, "bsc")).toBe(true);
    expect(chainReady(config, "robinhood")).toBe(false);
    expect(chainReady(config, "base")).toBe(false);
    expect(config.evm.base.quotes[0]?.decimals).toBe(6);
    expect(config.evm.bsc.quotes[0]?.decimals).toBe(18);
    expect(config.evm.bsc.nativeSymbol).toBe("BNB");
    expect(config.evm.base.nativeSymbol).toBe("ETH");
    expect(config.evm["bsc-testnet"].advertised).toBe(true);
    expect(config.evm["base-sepolia"].advertised).toBe(false);
    expect(chainReady(config, "bsc-testnet")).toBe(false);
  });

  it("rejects a Robinhood digest when the selected chain is bsc", async () => {
    const factory = "0x1111111111111111111111111111111111111111";
    const creator = "0x2222222222222222222222222222222222222222";
    const coin = "0x0000000000000000000000000000000000007a6c";
    const pair = "0x3333333333333333333333333333333333333333";
    const operator = "0x4444444444444444444444444444444444444444";
    const parsedFactory = parseAddress("bsc", factory);
    const parsedCreator = parseAddress("bsc", creator);
    const parsedCoin = parseAddress("bsc", coin);
    const parsedPair = parseAddress("bsc", pair);
    if (!parsedFactory || !parsedCreator || !parsedCoin || !parsedPair) throw new Error("fixture");
    const fields: LaunchFields = {
      chain: "bsc",
      creator: parsedCreator,
      coin: parsedCoin,
      pair: parsedPair,
      name: "doge",
      ticker: "DOGE",
      supply: 1_000_000n,
      deposit: 10n,
      solanaCluster: "mainnet",
      program: parsedFactory.wire,
      domain: "launch.example.invalid",
      uri: "https://launch.example.invalid",
      metadataUri: "https://launch.example.invalid/m",
    };
    const robinhoodDigest = eip712Digest({
      chainId: 4663,
      factory: factory as Address,
      creator: creator as Address,
      coin: coin as Address,
      pairAsset: pair as Address,
      name: "doge",
      ticker: "DOGE",
      uri: fields.metadataUri,
      supply: fields.supply,
      pairDeposit: fields.deposit,
      expiry: 1_700_000_600n,
      nonce: `0x${"11".repeat(32)}`,
    });
    const auth = {
      chain: "bsc" as const,
      scheme: "eip712-secp256k1" as const,
      name: "doge",
      ticker: "DOGE",
      expiry: 1_700_000_600,
      nonceHex: "11".repeat(32),
      signatureHex: `${"11".repeat(32)}${"00".repeat(31)}011b`,
      operator,
      digestHex: robinhoodDigest.slice(2),
      factory,
      creator,
      coin,
      pairAsset: pair,
      supply: 1_000_000n,
      pairDeposit: 10n,
      nonce: `0x${"11".repeat(32)}`,
    };
    const now = auth.expiry - 30;
    expect(await validateAuthorization(fields, { ...auth, chain: "robinhood" }, operator, now)).toMatch(/chain does not match/);
    expect(await validateAuthorization(fields, auth, operator, now)).toMatch(/digest does not match/);
  });
});

function hexToBytes(hex: string): Uint8Array {
  const body = hex.startsWith("0x") ? hex.slice(2) : hex;
  const out = new Uint8Array(body.length / 2);
  for (let i = 0; i < out.length; i += 1) out[i] = Number.parseInt(body.slice(i * 2, i * 2 + 2), 16);
  return out;
}
