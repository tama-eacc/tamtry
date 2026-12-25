/** @vitest-environment happy-dom */

import "./dialog-setup";
import { getPublicKeyAsync, signAsync } from "@noble/ed25519";
import { AddressLookupTableAccount, Keypair, PublicKey, Transaction, VersionedTransaction } from "@solana/web3.js";
import { act, type ReactElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { encodeFunctionData, encodeFunctionResult, type Address, type Hex } from "viem";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { parseAddress } from "@/lib/address";
import { expectedCommitment, type LaunchFields } from "@/lib/auth";
import { bytesToHex } from "@/lib/bytes";
import { readConfig, type PublicConfig } from "@/lib/config";
import { factoryAbi } from "@/lib/evm/calls";
import { loginMessage } from "@/lib/login";
import { authorizationHash, canonicalMessage } from "@/lib/message";
import { ACTIVE_LOOKUP_SLOT, staticLookupAddresses } from "@/lib/solana/build";

const PROGRAM = "CKMBrs9CxEKDFsV5MkwiS3ELFJTEqzZ6bVpyzzEvX9kq";
const HOOK = "HoJ8whWuncvdyQTfJm2ZQymkjhj9tViUDcR1vF4jCF79";
const WSOL = "So11111111111111111111111111111111111111112";
const LOOKUP = Keypair.generate().publicKey.toBase58();
const FACTORY = "0x1111111111111111111111111111111111111111" as Address;
const PAIR = "0x3333333333333333333333333333333333333333" as Address;
const WETH = "0x4444444444444444444444444444444444444444" as Address;
const MULTISIG = "0x5555555555555555555555555555555555555555" as Address;
const EVM_CREATOR = "0x2222222222222222222222222222222222222222";
const EVM_OPERATOR = "0x6666666666666666666666666666666666666666";
const CREATION_CODE = "0x6000" as Hex;
const OPERATOR_SECRET = new Uint8Array(32).fill(4);

const session = vi.hoisted(() => ({
  config: null as PublicConfig | null,
  creator: "",
  creatorKey: null as Keypair | null,
  signMessage: vi.fn(async () => new Uint8Array(64).fill(7)),
  signTransaction: vi.fn(async (tx: Transaction | VersionedTransaction) => {
    const key = session.creatorKey;
    if (!key) return tx;
    if (tx instanceof VersionedTransaction) tx.sign([key]);
    else tx.partialSign(key);
    return tx;
  }),
  signMessageAsync: vi.fn(async () => `0x${"11".repeat(65)}` as Hex),
  switchChainAsync: vi.fn(async () => undefined),
  writeContractAsync: vi.fn(async () => `0x${"22".repeat(32)}` as Hex),
  ethAddress: undefined as string | undefined,
}));

vi.mock("@/components/providers", () => ({
  useConnectModal: () => ({
    config: session.config,
    openConnect: () => undefined,
  }),
}));

vi.mock("@solana/wallet-adapter-react", () => ({
  useWallet: () => ({
    publicKey: session.creator ? new PublicKey(session.creator) : null,
    signMessage: session.signMessage,
    signTransaction: session.signTransaction,
  }),
}));

vi.mock("wagmi", () => ({
  useConnection: () => ({ address: session.ethAddress }),
  useSignMessage: () => ({ signMessageAsync: session.signMessageAsync }),
  useSwitchChain: () => ({ switchChainAsync: session.switchChainAsync }),
  useWriteContract: () => ({ writeContractAsync: session.writeContractAsync }),
}));

import { Connection } from "@solana/web3.js";
import { LaunchPage } from "@/components/launch-page";

const roots: Array<{ root: Root; host: HTMLDivElement }> = [];
let lastChallenge: Record<string, unknown> | null = null;
let operatorHex = "";

function lookupAccount(): AddressLookupTableAccount {
  return new AddressLookupTableAccount({
    key: new PublicKey(LOOKUP),
    state: {
      deactivationSlot: ACTIVE_LOOKUP_SLOT,
      lastExtendedSlot: 0,
      lastExtendedSlotStartIndex: 0,
      authority: undefined,
      addresses: staticLookupAddresses(new PublicKey(PROGRAM)),
    },
  });
}

function rfc3339(date: Date): string {
  return date.toISOString().replace(/\.\d{3}Z$/, "Z");
}

function jsonResponse(body: unknown): Response {
  return new Response(JSON.stringify(body), {
    status: 200,
    headers: { "content-type": "application/json" },
  });
}

async function challengeResponse(body: Record<string, unknown>): Promise<Response> {
  lastChallenge = body;
  const chain = body.chain === "solana" ? "solana" : body.chain;
  if (typeof chain !== "string" || typeof body.creator !== "string" || typeof body.coin !== "string" || typeof body.pair_asset !== "string") {
    throw new Error("challenge request");
  }
  const creator = parseAddress(chain === "solana" ? "solana" : "base", body.creator);
  const coin = parseAddress(chain === "solana" ? "solana" : "base", body.coin);
  const pair = parseAddress(chain === "solana" ? "solana" : "base", body.pair_asset);
  const program = parseAddress(chain === "solana" ? "solana" : "base", chain === "solana" ? PROGRAM : FACTORY);
  if (!creator || !coin || !pair || !program) throw new Error("challenge addresses");
  const fields: LaunchFields = {
    chain: chain === "solana" ? "solana" : "base",
    creator,
    coin,
    pair,
    name: String(body.name),
    ticker: String(body.ticker),
    supply: BigInt(String(body.supply)),
    deposit: BigInt(String(body.pair_deposit)),
    solanaCluster: "devnet",
    program: program.wire,
    domain: "launch.example.invalid",
    uri: "https://launch.example.invalid",
    metadataUri: String(body.metadata_uri),
  };
  const nonce = "ab".repeat(32);
  const issuedAt = rfc3339(new Date());
  const expirationDate = new Date(Date.now() + 240_000);
  const expiration = rfc3339(expirationDate);
  const message = loginMessage({
    chain: fields.chain,
    creatorDisplay: creator.loginDisplay,
    domain: fields.domain,
    uri: fields.uri,
    nonceHex: nonce,
    issuedAt,
    expiration,
    commitment: expectedCommitment(fields),
    solanaChainId: "solana:devnet",
  });
  return jsonResponse({
    nonce,
    message,
    expires_at: Math.floor(Date.parse(expiration) / 1000),
  });
}

async function launchResponse(body: Record<string, unknown>): Promise<Response> {
  if (!lastChallenge) throw new Error("launch before challenge");
  const creator = parseAddress("solana", String(lastChallenge.creator));
  const coin = parseAddress("solana", String(lastChallenge.coin));
  const pair = parseAddress("solana", String(lastChallenge.pair_asset));
  const program = parseAddress("solana", PROGRAM);
  if (!creator || !coin || !pair || !program) throw new Error("launch addresses");
  const nonce = new Uint8Array(32).fill(8);
  const expiry = Math.floor(Date.now() / 1000) + 300;
  const message = canonicalMessage({
    chainId: "solana-devnet",
    program: program.wire,
    creator: creator.wire,
    coin: coin.wire,
    pair: pair.wire,
    name: String(lastChallenge.name),
    ticker: String(lastChallenge.ticker),
    uri: String(lastChallenge.metadata_uri),
    supplyWhole: BigInt(String(lastChallenge.supply)),
    pairDeposit: BigInt(String(lastChallenge.pair_deposit)),
    expiry: BigInt(expiry),
    nonce,
  });
  const signature = await signAsync(authorizationHash(message), OPERATOR_SECRET);
  void body;
  return jsonResponse({
    chain: "solana",
    name: lastChallenge.name,
    ticker: lastChallenge.ticker,
    expiry,
    nonce_hex: bytesToHex(nonce),
    message_hex: bytesToHex(message),
    signature_hex: bytesToHex(signature),
    operator_pubkey_hex: operatorHex,
  });
}

function rpcResult(method: string, params: unknown): unknown {
  if (method === "eth_chainId") return "0x2105";
  if (method === "eth_call") {
    const call = Array.isArray(params) ? params[0] as { data?: string } : null;
    const data = call?.data ?? "";
    const selector = data.slice(0, 10);
    if (selector === encodeFunctionData({ abi: factoryAbi, functionName: "coinCreationCode" })) {
      return encodeFunctionResult({ abi: factoryAbi, functionName: "coinCreationCode", result: CREATION_CODE });
    }
    if (selector === encodeFunctionData({ abi: factoryAbi, functionName: "multisig" })) {
      return encodeFunctionResult({ abi: factoryAbi, functionName: "multisig", result: MULTISIG });
    }
    if (selector === encodeFunctionData({ abi: factoryAbi, functionName: "weth" })) {
      return encodeFunctionResult({ abi: factoryAbi, functionName: "weth", result: WETH });
    }
    return "0x";
  }
  return null;
}

async function handleFetch(input: RequestInfo | URL, init?: RequestInit): Promise<Response> {
  const url = String(input);
  if (url.includes("/v1/challenge")) {
    const body = JSON.parse(String(init?.body ?? "{}")) as Record<string, unknown>;
    return challengeResponse(body);
  }
  if (url.includes("/v1/launch")) {
    const body = JSON.parse(String(init?.body ?? "{}")) as Record<string, unknown>;
    return launchResponse(body);
  }
  if (url.includes("base.example.invalid") || url.includes("example.invalid/rpc")) {
    const payload = JSON.parse(String(init?.body ?? "{}")) as { id?: number; method?: string; params?: unknown } | Array<{ id?: number; method?: string; params?: unknown }>;
    const calls = Array.isArray(payload) ? payload : [payload];
    const replies = calls.map((call) => ({
      jsonrpc: "2.0",
      id: call.id ?? 1,
      result: rpcResult(call.method ?? "", call.params),
    }));
    return jsonResponse(Array.isArray(payload) ? replies : replies[0]);
  }
  throw new Error(`unexpected fetch ${url}`);
}

function render(ui: ReactElement) {
  const host = document.createElement("div");
  document.body.appendChild(host);
  const root = createRoot(host);
  act(() => {
    root.render(ui);
  });
  roots.push({ root, host });
  return host;
}

function setInput(label: string, value: string) {
  const field = [...document.querySelectorAll("label.field")].find((node) => node.textContent?.startsWith(label));
  const input = field?.querySelector("input");
  if (!(input instanceof HTMLInputElement)) throw new Error(`missing ${label}`);
  const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set;
  setter?.call(input, value);
  input.dispatchEvent(new Event("input", { bubbles: true }));
}

function button(label: string): HTMLButtonElement {
  const found = [...document.querySelectorAll("button")].find((node) => node.textContent === label);
  if (!(found instanceof HTMLButtonElement)) throw new Error(`missing ${label}`);
  return found;
}

async function waitFor(check: () => void, timeout = 4000) {
  const start = Date.now();
  let last: unknown;
  while (Date.now() - start < timeout) {
    try {
      check();
      return;
    } catch (err) {
      last = err;
      await act(async () => {
        await new Promise((resolve) => setTimeout(resolve, 20));
      });
    }
  }
  if (last) throw last;
  check();
}

function fillLaunchForm() {
  act(() => {
    setInput("Name", "test");
    setInput("Ticker", "TEST");
    setInput("Metadata URI", "https://tamtry.tech/test.json");
    setInput("Deposit amount", "1");
  });
}

beforeEach(async () => {
  lastChallenge = null;
  operatorHex = bytesToHex(await getPublicKeyAsync(OPERATOR_SECRET));
  session.creatorKey = Keypair.generate();
  session.creator = session.creatorKey.publicKey.toBase58();
  session.ethAddress = undefined;
  session.signMessage.mockClear();
  session.signTransaction.mockClear();
  session.signMessageAsync.mockClear();
  session.config = readConfig({
    NODE_ENV: "development",
    NEXT_PUBLIC_SOLANA_CLUSTER: "devnet",
    NEXT_PUBLIC_TAMTRY_SOLANA_RPC_URL: "https://api.devnet.solana.com",
    NEXT_PUBLIC_TAMTRY_SOLANA_PROGRAM_ID: PROGRAM,
    NEXT_PUBLIC_TAMTRY_SOLANA_HOOK_PROGRAM_ID: HOOK,
    NEXT_PUBLIC_TAMTRY_OPERATOR_PUBKEY: operatorHex,
    NEXT_PUBLIC_TAMTRY_SOLANA_QUOTES: JSON.stringify([
      { symbol: "SOL", address: WSOL, decimals: 9, tokenProgram: "spl", wrapNative: true },
    ]),
    NEXT_PUBLIC_SOLANA_ADDRESS_LOOKUP_TABLE: LOOKUP,
    NEXT_PUBLIC_TAMTRY_AUTH_URL: "https://auth.example.invalid",
    NEXT_PUBLIC_TAMTRY_AUTH_DOMAIN: "launch.example.invalid",
    NEXT_PUBLIC_TAMTRY_AUTH_URI: "https://launch.example.invalid",
    NEXT_PUBLIC_TAMTRY_BASE_RPC_URL: "https://base.example.invalid/rpc",
    NEXT_PUBLIC_TAMTRY_BASE_FACTORY_ADDRESS: FACTORY,
    NEXT_PUBLIC_TAMTRY_BASE_FEE_MULTISIG: MULTISIG,
    NEXT_PUBLIC_TAMTRY_BASE_OPERATOR: EVM_OPERATOR,
    NEXT_PUBLIC_TAMTRY_BASE_QUOTES: JSON.stringify([
      { symbol: "ETH", address: PAIR, decimals: 18, wrapNative: true },
    ]),
  });
  vi.stubGlobal("fetch", handleFetch);
  vi.spyOn(Connection.prototype, "getAddressLookupTable").mockResolvedValue({
    context: { slot: 1 },
    value: lookupAccount(),
  });
  vi.spyOn(Connection.prototype, "getAccountInfo").mockResolvedValue(null);
  vi.spyOn(Connection.prototype, "getLatestBlockhash").mockResolvedValue({
    blockhash: "11111111111111111111111111111111",
    lastValidBlockHeight: 100,
  });
  vi.spyOn(Connection.prototype, "simulateTransaction").mockResolvedValue({
    context: { slot: 1 },
    value: { err: null, logs: [], accounts: null, unitsConsumed: 0 },
  });
  vi.spyOn(Connection.prototype, "sendRawTransaction").mockResolvedValue("sig");
  vi.spyOn(Connection.prototype, "confirmTransaction").mockResolvedValue({
    context: { slot: 1 },
    value: { err: null },
  });
});

afterEach(() => {
  while (roots.length) {
    const current = roots.pop();
    if (!current) break;
    act(() => {
      current.root.unmount();
    });
    current.host.remove();
  }
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe("launch confirmation prompts", () => {
  it("keeps Sign challenge and Wrap SOL clickable while a Solana launch is working", async () => {
    render(<LaunchPage />);
    await waitFor(() => {
      expect(document.body.textContent).toMatch(/Local mint /);
    });
    fillLaunchForm();
    await act(async () => {
      button("Launch").click();
    });
    await waitFor(() => {
      expect(document.body.textContent).toContain("Sign the challenge");
    });
    expect(button("Working").disabled).toBe(true);
    const sign = button("Sign challenge");
    expect(sign.disabled).toBe(false);
    await act(async () => {
      sign.click();
    });
    await waitFor(() => {
      expect(document.body.textContent).toContain("Wrap SOL first");
    });
    expect(button("Working").disabled).toBe(true);
    const wrap = button("Wrap SOL");
    expect(wrap.disabled).toBe(false);
    await act(async () => {
      wrap.click();
    });
    await waitFor(() => {
      expect(document.body.textContent).toContain("Create the coin");
    });
    const open = button("Open wallet");
    expect(open.disabled).toBe(false);
    await act(async () => {
      open.click();
    });
    expect(session.signTransaction).toHaveBeenCalled();
  });

  it("keeps Sign challenge clickable while an EVM launch is working", async () => {
    session.ethAddress = EVM_CREATOR;
    session.creator = "";
    render(<LaunchPage />);
    await act(async () => {
      button("BASE").click();
    });
    fillLaunchForm();
    await act(async () => {
      button("Launch").click();
    });
    await waitFor(() => {
      expect(document.body.textContent ?? "").toContain("Sign the challenge");
    }, 8000);
    expect(button("Working").disabled).toBe(true);
    const sign = button("Sign challenge");
    expect(sign.disabled).toBe(false);
    await act(async () => {
      sign.click();
    });
    expect(session.switchChainAsync).toHaveBeenCalled();
  });
});
