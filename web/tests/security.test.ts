import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { getPublicKeyAsync, signAsync } from "@noble/ed25519";
import { parseAddress } from "@/lib/address";
import { validateAuthorization, validateChallenge, type LaunchFields } from "@/lib/auth";
import { bytesToHex } from "@/lib/bytes";
import { chainReady, readConfig } from "@/lib/config";
import { authorizationHash, canonicalMessage } from "@/lib/message";
import { coinFromPath, coinRoute, parseIndexerPayload } from "@/lib/indexer";
import { displayText, imageOk } from "@/lib/media";
import { connectSrc, contentSecurityPolicy, headersFile, injectHashes } from "../security/policy.mjs";

describe("product chrome", () => {
  it("keeps disclaimer banners out of the rendered shell and docs copy", () => {
    const shell = readFileSync(new URL("../components/shell.tsx", import.meta.url), "utf8");
    const docs = readFileSync(new URL("../lib/docs.ts", import.meta.url), "utf8");
    const layout = readFileSync(new URL("../app/layout.tsx", import.meta.url), "utf8");
    expect(shell).not.toContain("Experimental / Unaudited Beta");
    expect(shell).not.toContain("has not had an independent security audit");
    expect(shell).not.toContain("Do not use real funds.");
    expect(shell).not.toContain("beta-banner");
    expect(docs).not.toContain("Experimental / Unaudited Beta");
    expect(docs).not.toContain("Do not use real funds.");
    expect(layout).not.toContain("Experimental, unaudited beta");
    expect(shell).toContain("ConnectButton");
  });
});

describe("security headers", () => {
  it("denies frames, skips unsafe script sources, and matches the snapshot", () => {
    const policy = contentSecurityPolicy({});
    expect(policy).toContain("default-src 'none'");
    expect(policy).toContain("frame-ancestors 'none'");
    expect(policy).toContain("object-src 'none'");
    expect(policy).toContain("base-uri 'none'");
    expect(policy).not.toContain("unsafe-eval");
    expect(policy).not.toMatch(/script-src[^;]*unsafe-inline/);
    expect(policy).toContain("style-src-attr 'unsafe-inline'");
    expect(policy).toContain("worker-src 'self'");
    expect(policy).not.toMatch(/worker-src[^;]*blob:/);
    const file = headersFile({});
    expect(file).toContain("X-Frame-Options: DENY");
    expect(file).toContain("Strict-Transport-Security: max-age=31536000; includeSubDomains");
    expect(file).toContain("Referrer-Policy: no-referrer");
    expect(file).toContain("X-Content-Type-Options: nosniff");
    expect(file).toContain("Cross-Origin-Opener-Policy: same-origin-allow-popups");
    const redirects = readFileSync(new URL("../public/_redirects", import.meta.url), "utf8");
    expect(redirects).toContain("/coin/*  /coin/index.html  200");
    const next = readFileSync(new URL("../next.config.ts", import.meta.url), "utf8");
    expect(next).toContain("headerPairs");
    expect(next).toContain('output: "export"');
    const pkg = readFileSync(new URL("../package.json", import.meta.url), "utf8");
    expect(pkg).toContain('"dev": "next dev --webpack"');
  });

  it("lets next dev hydrate without weakening the production script policy", () => {
    const production = contentSecurityPolicy({ NODE_ENV: "production" });
    expect(production).not.toContain("unsafe-eval");
    expect(production).not.toMatch(/script-src[^;]*unsafe-inline/);
    expect(production).toContain("upgrade-insecure-requests");
    const development = contentSecurityPolicy({ NODE_ENV: "development" });
    expect(development).toContain("unsafe-eval");
    expect(development).toMatch(/script-src[^;]*unsafe-inline/);
    expect(development).not.toContain("upgrade-insecure-requests");
    expect(development).toContain("frame-ancestors 'none'");
    expect(development).not.toMatch(/worker-src[^;]*blob:/);
  });

  it("adds script hashes without opening unsafe-inline", () => {
    const policy = contentSecurityPolicy({});
    const next = injectHashes(policy, ["console.log(1)"], [".a{color:red}"]);
    expect(next).toContain("'sha256-");
    expect(next).not.toContain("unsafe-eval");
    expect(next).not.toMatch(/script-src[^;]*unsafe-inline/);
    expect(next).toContain("frame-ancestors 'none'");
  });

  it("allows configured BSC and Base RPC origins", () => {
    const src = connectSrc({
      NEXT_PUBLIC_TAMTRY_BSC_RPC_URL: "https://bsc.example.invalid/rpc",
      NEXT_PUBLIC_TAMTRY_BASE_RPC_URL: "https://base.example.invalid/rpc",
      NEXT_PUBLIC_TAMTRY_BSC_TESTNET_RPC_URL: "http://127.0.0.1:8545",
      NODE_ENV: "production",
    });
    expect(src).toContain("https://bsc.example.invalid");
    expect(src).toContain("https://base.example.invalid");
    expect(src).not.toContain("127.0.0.1");
  });
});

describe("authorization checks", () => {
  it("rejects a server message that swaps the name or the program", async () => {
    const secret = new Uint8Array(32).fill(4);
    const operator = await getPublicKeyAsync(secret);
    const creator = parseAddress("solana", "cGfHiC6Kgg3FpFZvgwGcswsCRtp4aBP2fzuXRQAtagc");
    const coin = creator;
    const pair = parseAddress("solana", "So11111111111111111111111111111111111111112");
    const program = parseAddress("solana", "CKMBrs9CxEKDFsV5MkwiS3ELFJTEqzZ6bVpyzzEvX9kq");
    if (!creator || !coin || !pair || !program) throw new Error("fixture");
    const fields: LaunchFields = {
      chain: "solana",
      creator,
      coin,
      pair,
      name: "doge",
      ticker: "DOGE",
      supply: 1_000_000n,
      deposit: 50n,
      solanaCluster: "localnet",
      program: program.wire,
      domain: "launch.example.invalid",
      uri: "https://launch.example.invalid",
      metadataUri: "https://launch.example.invalid/m",
    };
    const nonce = new Uint8Array(32).fill(8);
    const expiry = 1_700_000_600n;
    const message = canonicalMessage({
      chainId: "solana-localnet",
      program: program.wire,
      creator: creator.wire,
      coin: coin.wire,
      pair: pair.wire,
      name: fields.name,
      ticker: fields.ticker,
      uri: fields.metadataUri,
      supplyWhole: fields.supply,
      pairDeposit: fields.deposit,
      expiry,
      nonce,
    });
    const signature = await signAsync(authorizationHash(message), secret);
    const auth = {
      chain: "solana" as const,
      name: "doge",
      ticker: "DOGE",
      expiry: Number(expiry),
      nonceHex: bytesToHex(nonce),
      messageHex: bytesToHex(message),
      signatureHex: bytesToHex(signature),
      operatorPubkeyHex: bytesToHex(operator),
    };
    const now = Number(expiry) - 30;
    expect(await validateAuthorization(fields, auth, bytesToHex(operator), now)).toBeNull();
    const swapped = { ...auth, messageHex: bytesToHex(canonicalMessage({
      chainId: "solana-localnet",
      program: new Uint8Array(32).fill(1),
      uri: fields.metadataUri,
      creator: creator.wire,
      coin: coin.wire,
      pair: pair.wire,
      name: "doge",
      ticker: "DOGE",
      supplyWhole: fields.supply,
      pairDeposit: fields.deposit,
      expiry,
      nonce,
    })) };
    expect(await validateAuthorization(fields, swapped, bytesToHex(operator), now)).toMatch(/does not match/);
    expect(await validateAuthorization(fields, { ...auth, operatorPubkeyHex: "ab".repeat(32) }, bytesToHex(operator), now)).toMatch(/Operator/);
  });

  it("rejects a challenge whose domain or commitment was rewritten", () => {
    const creator = parseAddress("solana", "cGfHiC6Kgg3FpFZvgwGcswsCRtp4aBP2fzuXRQAtagc")!;
    const pair = parseAddress("solana", "So11111111111111111111111111111111111111112")!;
    const program = parseAddress("solana", "CKMBrs9CxEKDFsV5MkwiS3ELFJTEqzZ6bVpyzzEvX9kq")!;
    const fields: LaunchFields = {
      chain: "solana",
      creator,
      coin: creator,
      pair,
      name: "doge",
      ticker: "DOGE",
      supply: 1_000_000n,
      deposit: 50n,
      solanaCluster: "localnet",
      program: program.wire,
      domain: "launch.example.invalid",
      uri: "https://launch.example.invalid",
      metadataUri: "https://launch.example.invalid/m",
    };
    const bad = validateChallenge(fields, {
      nonce: "aa".repeat(32),
      message: "evil.example wants you to sign in with your Solana account:\n" + creator.loginDisplay,
      expiresAt: 10,
    }, 1);
    expect(bad).toBeTruthy();
  });
});

describe("inputs", () => {
  it("ignores program ids stuffed into the coin path", () => {
    expect(coinFromPath("/coin/Mint111?program=EvilProgram&mint=nope")).toBe("Mint111");
    expect(coinFromPath("/coin/Mint111/extra")).toBeNull();
    expect(coinRoute("/coin/Mint111/extra")).toBeNull();
    expect(coinFromPath("/explore?program=Evil")).toBeNull();
    expect(coinRoute("/coin/bsc/0x0000000000000000000000000000000000007a6c")).toEqual({
      chain: "bsc",
      address: "0x0000000000000000000000000000000000007a6c",
    });
    expect(coinRoute("/coin/0x0000000000000000000000000000000000007a6c")?.chain).toBeNull();
  });

  it("drops indexer rows that are not a name, ticker, and address", () => {
    const rows = parseIndexerPayload({
      coins: [
        { chain: "solana", address: "So11111111111111111111111111111111111111112", name: "  Wrapped  ", ticker: "sol" },
        { chain: "solana", address: "not an address", name: "x", ticker: "X" },
        { chain: "solana", address: "cGfHiC6Kgg3FpFZvgwGcswsCRtp4aBP2fzuXRQAtagc", name: "bad\nname", ticker: "BAD" },
        { chain: "solana", address: "cGfHiC6Kgg3FpFZvgwGcswsCRtp4aBP2fzuXRQAtagc", name: "<b>", ticker: "OK" },
        { chain: "ethereum", address: "0x0000000000000000000000000000000000007a6c", name: "a", ticker: "A" },
        { chain: "bsc", address: "0x0000000000000000000000000000000000007a6c", name: "halo", ticker: "HALO" },
      ],
    });
    expect(rows.map((row) => row.ticker)).toEqual(["SOL", "OK", "HALO"]);
    expect(rows.find((row) => row.ticker === "HALO")?.chain).toBe("bsc");
    expect(displayText("<script>alert(1)</script>")).toBe("scriptalert(1)/script");
    expect(displayText("doge")).toBe("doge");
  });

  it("rejects svg uploads and accepts a png header", () => {
    const png = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0, 0, 0, 0]);
    expect(imageOk(png, "image/png")).toBe(true);
    const svg = new TextEncoder().encode("<svg xmlns='http://www.w3.org/2000/svg'></svg>");
    expect(imageOk(svg, "image/svg+xml")).toBe(false);
    expect(imageOk(svg, "image/png")).toBe(false);
  });

  it("leaves chain config disabled when addresses are placeholders", () => {
    const config = readConfig({
      NEXT_PUBLIC_TAMTRY_SOLANA_PROGRAM_ID: "REPLACE_WITH_SOLANA_PROGRAM_ADDRESS",
      NEXT_PUBLIC_TAMTRY_FACTORY_ADDRESS: "",
      NEXT_PUBLIC_TAMTRY_AUTH_URL: "http://evil.example/auth",
    });
    expect(config.solanaProgram).toBeNull();
    expect(config.evm.robinhood.factory).toBeNull();
    expect(config.evm.bsc.factory).toBeNull();
    expect(config.authUrl).toBeNull();
  });

  it("keeps Solana closed without a separate, valid hook program id", () => {
    const base = {
      NEXT_PUBLIC_TAMTRY_SOLANA_PROGRAM_ID: "CKMBrs9CxEKDFsV5MkwiS3ELFJTEqzZ6bVpyzzEvX9kq",
      NEXT_PUBLIC_TAMTRY_SOLANA_RPC_URL: "https://rpc.example.invalid/sol",
      NEXT_PUBLIC_SOLANA_CLUSTER: "devnet",
      NEXT_PUBLIC_TAMTRY_AUTH_URL: "https://auth.example.invalid",
      NEXT_PUBLIC_TAMTRY_OPERATOR_PUBKEY: "ab".repeat(32),
      NEXT_PUBLIC_TAMTRY_SOLANA_QUOTES: JSON.stringify([
        { symbol: "SOL", address: "So11111111111111111111111111111111111111112", decimals: 9, tokenProgram: "spl", wrapNative: true },
      ]),
    };
    const missing = readConfig(base);
    expect(missing.solanaHookProgram).toBeNull();
    expect(chainReady(missing, "solana")).toBe(false);
    const same = readConfig({ ...base, NEXT_PUBLIC_TAMTRY_SOLANA_HOOK_PROGRAM_ID: base.NEXT_PUBLIC_TAMTRY_SOLANA_PROGRAM_ID });
    expect(same.solanaHookProgram).toBeNull();
    expect(chainReady(same, "solana")).toBe(false);
    const placeholder = readConfig({ ...base, NEXT_PUBLIC_TAMTRY_SOLANA_HOOK_PROGRAM_ID: "REPLACE_WITH_HOOK_PROGRAM_ADDRESS" });
    expect(placeholder.solanaHookProgram).toBeNull();
    const ready = readConfig({ ...base, NEXT_PUBLIC_TAMTRY_SOLANA_HOOK_PROGRAM_ID: "HoJ8whWuncvdyQTfJm2ZQymkjhj9tViUDcR1vF4jCF79" });
    expect(ready.solanaHookProgram).toBe("HoJ8whWuncvdyQTfJm2ZQymkjhj9tViUDcR1vF4jCF79");
    expect(chainReady(ready, "solana")).toBe(true);
  });
});
