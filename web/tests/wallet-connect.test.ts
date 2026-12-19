import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { chainReady, readConfig } from "@/lib/config";
import {
  blockedWalletMessage,
  missingWalletMessage,
  noWalletMessage,
  sortWallets,
  walletConnectMessage,
  walletIsConnectable,
} from "@/lib/wallet-connect";

const DEVNET_ENV = {
  NODE_ENV: "development",
  NEXT_PUBLIC_SOLANA_CLUSTER: "devnet",
  NEXT_PUBLIC_TAMTRY_SOLANA_RPC_URL: "https://api.devnet.solana.com",
  NEXT_PUBLIC_TAMTRY_SOLANA_PROGRAM_ID: "CKMBrs9CxEKDFsV5MkwiS3ELFJTEqzZ6bVpyzzEvX9kq",
  NEXT_PUBLIC_TAMTRY_SOLANA_HOOK_PROGRAM_ID: "HoJ8whWuncvdyQTfJm2ZQymkjhj9tViUDcR1vF4jCF79",
  NEXT_PUBLIC_TAMTRY_OPERATOR_PUBKEY: "ab".repeat(32),
  NEXT_PUBLIC_TAMTRY_SOLANA_QUOTES: JSON.stringify([
    { symbol: "SOL", address: "So11111111111111111111111111111111111111112", decimals: 9, tokenProgram: "spl", wrapNative: true },
  ]),
  NEXT_PUBLIC_SOLANA_ADDRESS_LOOKUP_TABLE: "So11111111111111111111111111111111111111112",
  NEXT_PUBLIC_TAMTRY_AUTH_URL: "http://127.0.0.1:8080",
};

describe("solana wallet connect", () => {
  it("treats a complete Solana Devnet config as ready", () => {
    const config = readConfig(DEVNET_ENV);
    expect(config.solanaCluster).toBe("devnet");
    expect(config.solanaRpc).toBe("https://api.devnet.solana.com");
    expect(config.solanaQuotes[0]?.tokenProgram).toBe("spl");
    expect(config.authUrl).toBe("http://127.0.0.1:8080");
    expect(chainReady(config, "solana")).toBe(true);
  });

  it("reads public env through static process.env fields so the browser bundle can inline them", () => {
    const source = readFileSync(new URL("../lib/config.ts", import.meta.url), "utf8");
    expect(source).toContain("process.env.NEXT_PUBLIC_TAMTRY_SOLANA_RPC_URL");
    expect(source).toContain("process.env.NEXT_PUBLIC_SOLANA_CLUSTER");
    expect(source).toContain("process.env.NEXT_PUBLIC_TAMTRY_AUTH_URL");
    expect(source).not.toMatch(/env\[key\] = process\.env/);
  });

  it("connects the selected wallet instead of only selecting it", () => {
    const source = readFileSync(new URL("../components/connect.tsx", import.meta.url), "utf8");
    expect(source).toContain("select(name)");
    expect(source).toContain("void connect()");
    expect(source).toContain("walletConnectMessage");
    expect(source).toContain("blockedWalletMessage");
    const providers = readFileSync(new URL("../components/providers.tsx", import.meta.url), "utf8");
    expect(providers).toContain("autoConnect={false}");
    expect(providers).toContain("PhantomWalletAdapter");
    expect(providers).toContain("SolflareWalletAdapter");
    expect(providers).toContain("BackpackWalletAdapter");
  });

  it("sorts installed wallets first and explains a missing or rejected wallet", () => {
    expect(walletIsConnectable("Installed")).toBe(true);
    expect(walletIsConnectable("Loadable")).toBe(false);
    expect(walletIsConnectable("NotDetected")).toBe(false);
    expect(blockedWalletMessage("Solflare", "Loadable")).toMatch(/embedded frame/);
    const sorted = sortWallets([
      { readyState: "NotDetected", adapter: { name: "Phantom" } },
      { readyState: "Installed", adapter: { name: "Solflare" } },
      { readyState: "NotDetected", adapter: { name: "Backpack" } },
    ]);
    expect(sorted.map((wallet) => wallet.adapter.name)).toEqual(["Solflare", "Backpack", "Phantom"]);
    expect(missingWalletMessage("Phantom")).toMatch(/Phantom is not installed/);
    expect(noWalletMessage()).toMatch(/Phantom, Solflare, or Backpack/);
    expect(walletConnectMessage(new Error("User rejected the request"))).toBe("Wallet rejected the connection.");
    expect(walletConnectMessage(new Error("Unexpected adapter failure"))).toBe("Unexpected adapter failure");
  });
});
