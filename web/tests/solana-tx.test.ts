import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { AddressLookupTableAccount, Keypair, PublicKey, SystemProgram, Transaction, TransactionInstruction } from "@solana/web3.js";
import { describe, expect, it } from "vitest";
import { KNOWN_SOLANA_PROGRAMS } from "@/lib/address";
import { bytesToHex, hexToBytes } from "@/lib/bytes";
import { authorizationHash, canonicalMessage } from "@/lib/message";
import {
  ACTIVE_LOOKUP_SLOT,
  assertLookupCovers,
  buildClaimHolderTx,
  buildCreateCoinTx,
  buildCrankTx,
  buildSwapTx,
  buildWsolCloseTx,
  buildWsolWrapTx,
  PACKET_LIMIT,
  PACKET_MARGIN,
  packetBytes,
  partialSignMint,
  staticLookupAddresses,
  wsolShortfall,
} from "@/lib/solana/build";
import { decodeHolder, decodePool } from "@/lib/solana/decode";
import {
  anchorDiscriminator,
  assertAllowedPrograms,
  createCoinInstruction,
  ed25519Authorizes,
  ed25519Instruction,
  frozenDiscriminator,
  wrapWsol,
  wsolAccountProblem,
  computeLimit,
  TOKEN_PROGRAM,
  WSOL_MINT,
} from "@/lib/solana/instructions";

const PROGRAM = "CKMBrs9CxEKDFsV5MkwiS3ELFJTEqzZ6bVpyzzEvX9kq";
const HOOK = "HoJ8whWuncvdyQTfJm2ZQymkjhj9tViUDcR1vF4jCF79";
const MINT = "cGfHiC6Kgg3FpFZvgwGcswsCRtp4aBP2fzuXRQAtagc";
const CREATOR = Keypair.generate().publicKey.toBase58();
const WSOL = KNOWN_SOLANA_PROGRAMS.wsol;
const USDC = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";

function fields() {
  const nonce = new Uint8Array(32).fill(9);
  const operator = new Uint8Array(32).fill(7);
  const message = canonicalMessage({
    chainId: "solana-localnet",
    program: new PublicKey(PROGRAM).toBytes(),
    creator: new PublicKey(CREATOR).toBytes(),
    coin: new PublicKey(MINT).toBytes(),
    pair: new PublicKey(WSOL).toBytes(),
    name: "doge",
    ticker: "DOGE",
    uri: "https://launch.example.invalid/m/1",
    supplyWhole: 1_000_000n,
    pairDeposit: 50_000_000n,
    expiry: 1_700_000_000n,
    nonce,
  });
  return { nonce, operator, message, signature: new Uint8Array(64).fill(3) };
}

describe("solana transaction builders", () => {
  it("locks Anchor discriminators to sha256(global:name)", () => {
    for (const name of ["create_coin", "swap", "claim_holder", "claim_creator", "crank_buyback", "open_holder"] as const) {
      expect(bytesToHex(anchorDiscriminator(name))).toBe(bytesToHex(frozenDiscriminator(name)));
    }
    expect(bytesToHex(frozenDiscriminator("create_coin"))).toBe("d0552225ebb66f4e");
    expect(bytesToHex(frozenDiscriminator("swap"))).toBe("f8c69e91e17587c8");
    expect(bytesToHex(frozenDiscriminator("open_holder"))).toBe("8ad2d39f8cac1c41");
  });

  it("records the legacy full-message packet and fits the hash transaction under the limit", () => {
    const { nonce, operator, message, signature } = fields();
    const legacy = legacyFullCreate({ nonce, operator, message, signature });
    // The previous preimage, plus wrap, was 1323 bytes. Version 2 adds the URI
    // hash and a longer cluster id (1364). The separate hook program adds one
    // more 32-byte account key, so the same shape is 1396 and still over 1232.
    expect(legacy, `legacy full-message packet is ${legacy} bytes`).toBe(1396);

    const bare = buildCreateCoinTx({
      configuredProgram: PROGRAM,
      tamtryProgram: PROGRAM,
      hookProgram: HOOK,
      creator: CREATOR,
      mint: MINT,
      quoteMint: WSOL,
      quoteTokenProgram: "spl",
      wrapNative: true,
      name: "doge",
      ticker: "DOGE",
      uri: "https://launch.example.invalid/m/1",
      supplyWhole: 1_000_000n,
      quoteDeposit: 50_000_000n,
      expiry: 1_700_000_000n,
      nonce,
      operator,
      signature,
      message,
    });
    expect(bare.fits).toBe(false);
    expect(bare.versioned).toBeNull();
    const createIxs = bare.transaction.instructions;
    expect(createIxs[0]?.programId.toBase58()).toBe(KNOWN_SOLANA_PROGRAMS.computeBudget);
    const ed = createIxs[1];
    expect(ed?.programId.toBase58()).toBe(KNOWN_SOLANA_PROGRAMS.ed25519);
    expect(ed?.data.length).toBe(144);
    expect(ed25519Authorizes(Uint8Array.from(ed!.data), operator, authorizationHash(message))).toBe(true);
    expect(ed25519Authorizes(Uint8Array.from(ed!.data), operator, message)).toBe(false);
    expect(createIxs.some((ix) => ix.data.length === 1 && ix.data[0] === 17)).toBe(false);
    expect(createIxs.some((ix) => ix.programId.equals(SystemProgram.programId))).toBe(false);
    const create = createIxs[createIxs.length - 1];
    expect(create?.programId.toBase58()).toBe(PROGRAM);
    expect(bytesToHex(Uint8Array.from(create!.data).slice(0, 8))).toBe("d0552225ebb66f4e");
    const mintKey = create?.keys.find((key) => key.pubkey.toBase58() === MINT);
    expect(mintKey?.isSigner).toBe(true);
    expect(mintKey?.isWritable).toBe(true);

    const lookup = lookupFor(PROGRAM);
    const worstUri = `https://launch.example.invalid/${"u".repeat(200 - "https://launch.example.invalid/".length)}`;
    expect(worstUri.length).toBe(200);
    const packed = buildCreateCoinTx({
      configuredProgram: PROGRAM,
      tamtryProgram: PROGRAM,
      hookProgram: HOOK,
      creator: CREATOR,
      mint: MINT,
      quoteMint: USDC,
      quoteTokenProgram: "token2022",
      wrapNative: false,
      name: "n".repeat(32),
      ticker: "T".repeat(10),
      uri: worstUri,
      supplyWhole: 1_000_000_000_000n,
      quoteDeposit: 50_000_000n,
      expiry: 1_700_000_000n,
      nonce,
      operator,
      signature,
      message,
      lookup,
    });
    expect(packed.versioned).not.toBeNull();
    expect(packed.versioned?.message.header.numRequiredSignatures).toBe(2);
    const staticKeys = packed.versioned?.message.staticAccountKeys.map((key) => key.toBase58()) ?? [];
    expect(staticKeys).toContain(PROGRAM);
    expect(staticKeys).toContain(CREATOR);
    expect(staticKeys).toContain(MINT);
    // Invoked program ids stay in the signed message. web3.js will not load them from a lookup table.
    expect(staticKeys).toContain(KNOWN_SOLANA_PROGRAMS.ed25519);
    const [config] = PublicKey.findProgramAddressSync([Buffer.from("config")], new PublicKey(PROGRAM));
    expect(staticKeys).not.toContain(config.toBase58());
    expect(staticKeys).not.toContain(KNOWN_SOLANA_PROGRAMS.instructions);
    expect(packed.versioned?.message.addressTableLookups[0]?.readonlyIndexes.length).toBeGreaterThan(0);
    // The hook program id is a static key (32 bytes more than when Tamtry was
    // its own hook). The worst case still keeps the 32-byte margin.
    expect(staticKeys).toContain(HOOK);
    expect(packed.bytes, `worst packet ${packed.bytes}`).toBe(1183);
    expect(packed.bytes).toBeLessThanOrEqual(PACKET_LIMIT - PACKET_MARGIN);
    expect(packed.fits).toBe(true);
    const listed = new Set(staticLookupAddresses(new PublicKey(PROGRAM)).map((key) => key.toBase58()));
    expect(listed.has(PROGRAM)).toBe(false);
    const tampered = new AddressLookupTableAccount({
      key: lookup.key,
      state: {
        ...lookup.state,
        addresses: lookup.state.addresses.map((key) => key.equals(SystemProgram.programId) ? Keypair.generate().publicKey : key),
      },
    });
    expect(() => assertLookupCovers(tampered, new PublicKey(PROGRAM))).toThrow(/missing a static account/);
  });

  it("wraps WSOL into the owner's account and closes it back to that owner", () => {
    expect(wsolShortfall(null, 50n)).toEqual({ ataExists: false, lamports: 50n });
    expect(wsolShortfall(20n, 50n)).toEqual({ ataExists: true, lamports: 30n });
    expect(wsolShortfall(50n, 50n)).toEqual({ ataExists: true, lamports: 0n });
    const wrap = buildWsolWrapTx({ tamtryProgram: PROGRAM, owner: CREATOR, lamports: 50n, ataExists: false });
    const transfer = wrap.transaction.instructions.find((ix) => ix.programId.equals(SystemProgram.programId));
    expect(transfer?.keys[0]?.pubkey.toBase58()).toBe(CREATOR);
    expect(transfer?.keys[1]?.pubkey.equals(transfer!.keys[0]!.pubkey)).toBe(false);
    expect(wrap.transaction.instructions.some((ix) => ix.programId.toBase58() === PROGRAM)).toBe(false);
    expect(wrap.fits).toBe(true);
    expect(wrap.bytes).toBeLessThan(PACKET_LIMIT);
    const close = buildWsolCloseTx({ tamtryProgram: PROGRAM, owner: CREATOR });
    const ix = close.transaction.instructions[0];
    expect(ix?.data[0]).toBe(9);
    expect(ix?.keys[1]?.pubkey.toBase58()).toBe(CREATOR);
    expect(ix?.keys[2]?.pubkey.toBase58()).toBe(CREATOR);
    expect(ix?.keys[2]?.isSigner).toBe(true);
    expect(close.summary.join(" ")).toMatch(/this wallet/);
    const printed = execFileSync(process.execPath, ["scripts/print-address-lookup-table.mjs", PROGRAM], {
      cwd: fileURLToPath(new URL("..", import.meta.url)),
      encoding: "utf8",
    });
    const fromScript = printed.split("\n").filter((line) => /^[1-9A-HJ-NP-Za-km-z]{32,44}$/.test(line));
    expect(fromScript).toEqual(staticLookupAddresses(new PublicKey(PROGRAM)).map((key) => key.toBase58()));
    const owner = new Uint8Array(32).fill(7);
    const good = wsolAccount(owner, 0, owner);
    expect(wsolAccountProblem(good, owner)).toBeNull();
    const delegated = wsolAccount(owner, 1, owner);
    expect(wsolAccountProblem(delegated, owner)).toMatch(/delegate/);
    const stranger = new Uint8Array(32).fill(9);
    const closedByOther = wsolAccount(owner, 0, stranger);
    expect(wsolAccountProblem(closedByOther, owner)).toMatch(/close authority/);
    const raw = wsolAccount(owner, 0, owner);
    raw[108] = 0;
    expect(wsolAccountProblem(raw, owner)).toMatch(/not initialized/);
    const wrongMint = wsolAccount(owner, 0, owner);
    wrongMint.fill(0, 0, 32);
    expect(wsolAccountProblem(wrongMint, owner)).toMatch(/mint/);
    const wrongOwner = wsolAccount(stranger, 0, stranger);
    expect(wsolAccountProblem(wrongOwner, owner)).toMatch(/owned/);
    const notNative = wsolAccount(owner, 0, owner);
    new DataView(notNative.buffer).setUint32(109, 0, true);
    expect(wsolAccountProblem(notNative, owner)).toMatch(/native/);
    expect(printed).toContain("does not connect or sign");
    expect(printed).not.toContain("keys/");
  });

  it("accepts a mint that does not end in tagc and refuses a program outside the allowlist", () => {
    const { nonce, operator, message, signature } = fields();
    const built = buildCreateCoinTx({
      configuredProgram: PROGRAM,
      tamtryProgram: PROGRAM,
      hookProgram: HOOK,
      creator: CREATOR,
      mint: CREATOR,
      quoteMint: WSOL,
      quoteTokenProgram: "spl",
      wrapNative: false,
      name: "doge",
      ticker: "DOGE",
      uri: "https://launch.example.invalid/m",
      supplyWhole: 1_000_000n,
      quoteDeposit: 1n,
      expiry: 10n,
      nonce,
      operator,
      signature,
      message,
    });
    const mintKey = built.transaction.instructions.at(-1)?.keys.find((key) => key.pubkey.toBase58() === CREATOR);
    expect(mintKey?.isSigner).toBe(true);
    const foreign = new TransactionInstruction({
      programId: new PublicKey(MINT),
      keys: [],
      data: Buffer.alloc(0),
    });
    expect(() => assertAllowedPrograms([foreign], PROGRAM)).toThrow(/allowlist/);
  });

  it("opens the holder account before a buy when the record is missing", () => {
    const buy = buildSwapTx({
      configuredProgram: PROGRAM,
      tamtryProgram: PROGRAM,
      hookProgram: HOOK,
      user: CREATOR,
      mint: MINT,
      quoteMint: WSOL,
      quoteTokenProgram: "spl",
      wrapNative: true,
      side: "buy",
      amountIn: 1_000_000n,
      minOut: 1n,
      holderExists: false,
    });
    const names = buy.transaction.instructions.map((ix) => ix.programId.toBase58());
    expect(names).toContain(PROGRAM);
    const open = buy.transaction.instructions.find((ix) => bytesToHex(Uint8Array.from(ix.data).slice(0, 8)) === "8ad2d39f8cac1c41");
    expect(open).toBeTruthy();
    expect(buy.summary[0]).toMatch(/open_holder/);
    const present = buildSwapTx({
      configuredProgram: PROGRAM,
      tamtryProgram: PROGRAM,
      hookProgram: HOOK,
      user: CREATOR,
      mint: MINT,
      quoteMint: WSOL,
      quoteTokenProgram: "spl",
      wrapNative: false,
      side: "sell",
      amountIn: 1n,
      minOut: 1n,
      holderExists: true,
    });
    expect(present.transaction.instructions.some((ix) => bytesToHex(Uint8Array.from(ix.data).slice(0, 8)) === "8ad2d39f8cac1c41")).toBe(false);
    const swap = present.transaction.instructions.at(-1);
    expect(bytesToHex(Uint8Array.from(swap!.data).slice(0, 8))).toBe("f8c69e91e17587c8");
    expect(swap!.data[8]).toBe(1);
  });

  it("names the separate hook program in create and swap, and refuses a missing or same-id hook", () => {
    const { nonce, operator, message, signature } = fields();
    const hook = new PublicKey(HOOK);
    const mint = new PublicKey(MINT);
    const metas = PublicKey.findProgramAddressSync([Buffer.from("extra-account-metas"), mint.toBuffer()], hook)[0];
    const signer = PublicKey.findProgramAddressSync([Buffer.from("hook-authority")], hook)[0];
    const createArgs = {
      configuredProgram: PROGRAM,
      tamtryProgram: PROGRAM,
      hookProgram: HOOK as string | null,
      creator: CREATOR,
      mint: MINT,
      quoteMint: WSOL,
      quoteTokenProgram: "spl" as const,
      wrapNative: true,
      name: "doge",
      ticker: "DOGE",
      uri: "https://launch.example.invalid/m/1",
      supplyWhole: 1_000_000n,
      quoteDeposit: 50_000_000n,
      expiry: 1_700_000_000n,
      nonce,
      operator,
      signature,
      message,
    };
    const create = buildCreateCoinTx(createArgs).transaction.instructions.at(-1)!;
    expect(create.keys[4]?.pubkey.toBase58()).toBe(HOOK);
    expect(create.keys[6]?.pubkey.equals(metas)).toBe(true);
    expect(create.keys[6]?.isWritable).toBe(true);
    expect(() => buildCreateCoinTx({ ...createArgs, hookProgram: null })).toThrow(/hook program/);
    expect(() => buildCreateCoinTx({ ...createArgs, hookProgram: PROGRAM })).toThrow(/hook program/);

    const swapArgs = {
      configuredProgram: PROGRAM,
      tamtryProgram: PROGRAM,
      hookProgram: HOOK as string | null,
      user: CREATOR,
      mint: MINT,
      quoteMint: WSOL,
      quoteTokenProgram: "spl" as const,
      wrapNative: false,
      side: "buy" as const,
      amountIn: 1n,
      minOut: 1n,
      holderExists: true,
    };
    const swap = buildSwapTx(swapArgs).transaction.instructions.at(-1)!;
    const config = PublicKey.findProgramAddressSync([Buffer.from("config")], new PublicKey(PROGRAM))[0];
    expect(swap.keys.length).toBe(19);
    expect(swap.keys[10]?.pubkey.equals(metas)).toBe(true);
    expect(swap.keys[11]?.pubkey.toBase58()).toBe(HOOK);
    expect(swap.keys[12]?.pubkey.equals(signer)).toBe(true);
    expect(swap.keys[13]?.pubkey.toBase58()).toBe(PROGRAM);
    expect(swap.keys[18]?.pubkey.equals(config)).toBe(true);
    expect(swap.keys[18]?.isSigner).toBe(false);
    expect(swap.keys[18]?.isWritable).toBe(false);
    for (const key of swap.keys.slice(10, 14)) {
      expect(key.isSigner).toBe(false);
      expect(key.isWritable).toBe(false);
    }
    expect(() => buildSwapTx({ ...swapArgs, hookProgram: null })).toThrow(/hook program/);
    expect(() => buildSwapTx({ ...swapArgs, hookProgram: PROGRAM })).toThrow(/hook program/);
  });

  it("encodes claim and crank against the configured program only", () => {
    const claim = buildClaimHolderTx({
      configuredProgram: PROGRAM,
      tamtryProgram: PROGRAM,
      user: CREATOR,
      mint: MINT,
      quoteMint: WSOL,
      quoteTokenProgram: "spl",
    });
    expect(claim.transaction.instructions.at(-1)?.programId.toBase58()).toBe(PROGRAM);
    expect(bytesToHex(Uint8Array.from(claim.transaction.instructions.at(-1)!.data))).toBe("9bc8353867160ca1");
    const crank = buildCrankTx({
      configuredProgram: PROGRAM,
      tamtryProgram: PROGRAM,
      cranker: CREATOR,
      mint: MINT,
      quoteMint: WSOL,
      quoteTokenProgram: "spl",
      maxIn: 10n,
      minOut: 1n,
    });
    expect(bytesToHex(Uint8Array.from(crank.transaction.instructions.at(-1)!.data).slice(0, 8))).toBe("25d7018b930563c6");
    expect(() => buildCrankTx({ ...{
      configuredProgram: PROGRAM,
      tamtryProgram: PROGRAM, cranker: CREATOR, mint: MINT, quoteMint: WSOL, quoteTokenProgram: "spl" as const, maxIn: 0n, minOut: 1n,
    } })).toThrow(/max/);
  });

  it("signs with a one-time mint that does not end in tagc and then wipes the secret", () => {
    const mint = Keypair.generate();
    const secret = new Uint8Array(mint.secretKey.subarray(0, 32));
    const tx = new Transaction();
    tx.feePayer = mint.publicKey;
    tx.recentBlockhash = "11111111111111111111111111111111";
    partialSignMint(tx, secret);
    expect(secret.every((byte) => byte === 0)).toBe(true);
    expect(tx.signatures.some((row) => row.publicKey.equals(mint.publicKey) && row.signature)).toBe(true);
  });

  it("wipes a mint secret that cannot sign", () => {
    const secret = new Uint8Array(16).fill(9);
    const tx = new Transaction();
    tx.feePayer = Keypair.generate().publicKey;
    tx.recentBlockhash = "11111111111111111111111111111111";
    expect(() => partialSignMint(tx, secret)).toThrow();
    expect(secret.every((byte) => byte === 0)).toBe(true);
  });
});

describe("account decode", () => {
  it("reads a pool and a holder laid out like the Anchor accounts", () => {
    const pool = decodePool(poolBytes());
    expect(pool?.name).toBe("doge");
    expect(pool?.ticker).toBe("DOGE");
    expect(pool?.coinReserve).toBe(42n);
    expect(pool?.holderIndex).toBe((1n << 64n) + 7n);
    expect(pool?.busy).toBe(0);
    const holder = decodeHolder(holderBytes());
    expect(holder?.balance).toBe(9n);
    expect(holder?.weightBps).toBe(10_000n);
    expect(holder?.pending).toBe(3n);
  });
});

function u32(n: number): Buffer {
  const b = Buffer.alloc(4);
  b.writeUInt32LE(n);
  return b;
}
function u64(n: bigint): Buffer {
  const b = Buffer.alloc(8);
  b.writeBigUInt64LE(n);
  return b;
}
function u128(n: bigint): Buffer {
  const b = Buffer.alloc(16);
  b.writeBigUInt64LE(n & 0xffff_ffff_ffff_ffffn, 0);
  b.writeBigUInt64LE(n >> 64n, 8);
  return b;
}
function str(value: string): Buffer {
  return Buffer.concat([u32(value.length), Buffer.from(value)]);
}

function poolBytes(): Uint8Array {
  const pk = (fill: number) => Buffer.alloc(32, fill);
  return Buffer.concat([
    Buffer.alloc(8),
    pk(1), pk(2), pk(3), pk(4), pk(5),
    str("doge"), str("DOGE"), str("https://launch.example.invalid/m"),
    u64(1_000_000n), u64(42n), u64(8n), u64(1n), u64(1n), u64(1n), u64(1n),
    u128((1n << 64n) + 7n), u128(0n), u64(0n), u64(10n), Buffer.from([0, 4]),
  ]);
}

function holderBytes(): Uint8Array {
  return Buffer.concat([
    Buffer.alloc(8),
    Buffer.alloc(32, 1),
    Buffer.alloc(32, 2),
    u64(9n), u64(10_000n), u64(100n), u128(0n), u64(3n), Buffer.from([7]),
  ]);
}

describe("ed25519 layout", () => {
  it("matches the shared vector and rejects a shifted offset", () => {
    const doc = JSON.parse(readFileSync(new URL("../../crates/tamtry-message/vectors.json", import.meta.url), "utf8")) as {
      ed25519: { operator_hex: string; signature_hex: string; payload_hex: string; instruction_hex: string };
    };
    const operator = hexToBytes(doc.ed25519.operator_hex)!;
    const signature = hexToBytes(doc.ed25519.signature_hex)!;
    const payload = hexToBytes(doc.ed25519.payload_hex)!;
    const ix = ed25519Instruction(operator, signature, payload);
    expect(bytesToHex(Uint8Array.from(ix.data))).toBe(doc.ed25519.instruction_hex);
    expect(ed25519Authorizes(Uint8Array.from(ix.data), operator, payload)).toBe(true);
    const shifted = Uint8Array.from(ix.data);
    shifted[14] = 0;
    expect(ed25519Authorizes(shifted, operator, payload)).toBe(false);
    expect(() => ed25519Instruction(operator, signature, new Uint8Array([1, 2, 3]))).toThrow(/ed25519/);
  });
});

function lookupFor(program: string): AddressLookupTableAccount {
  return new AddressLookupTableAccount({
    key: Keypair.generate().publicKey,
    state: {
      deactivationSlot: ACTIVE_LOOKUP_SLOT,
      lastExtendedSlot: 0,
      lastExtendedSlotStartIndex: 0,
      authority: undefined,
      addresses: staticLookupAddresses(new PublicKey(program)),
    },
  });
}

/** The pre-change create packet: full message, WSOL wrap, and create_coin. */
function legacyFullCreate(args: { nonce: Uint8Array; operator: Uint8Array; message: Uint8Array; signature: Uint8Array }): number {
  const creator = new PublicKey(CREATOR);
  const tx = new Transaction();
  tx.feePayer = creator;
  tx.recentBlockhash = "11111111111111111111111111111111";
  tx.add(computeLimit(800_000));
  tx.add(legacyEd25519(args.operator, args.signature, args.message));
  for (const ix of wrapWsol(creator, 50_000_000n)) tx.add(ix);
  tx.add(createCoinInstruction({
    programId: new PublicKey(PROGRAM),
    hookProgramId: new PublicKey(HOOK),
    creator,
    mint: new PublicKey(MINT),
    quoteMint: WSOL_MINT,
    quoteTokenProgram: TOKEN_PROGRAM,
    name: "doge",
    ticker: "DOGE",
    uri: "https://launch.example.invalid/m/1",
    supplyWhole: 1_000_000n,
    quoteDeposit: 50_000_000n,
    expiry: 1_700_000_000n,
    nonce: args.nonce,
  }));
  return packetBytes(tx);
}

function wsolAccount(owner: Uint8Array, delegateTag: number, closeAuthority: Uint8Array): Uint8Array {
  const data = new Uint8Array(165);
  data.set(WSOL_MINT.toBytes(), 0);
  data.set(owner, 32);
  data[108] = 1;
  const view = new DataView(data.buffer);
  view.setUint32(72, delegateTag, true);
  view.setUint32(109, 1, true);
  view.setUint32(129, 1, true);
  data.set(closeAuthority, 133);
  return data;
}

function legacyEd25519(operator: Uint8Array, signature: Uint8Array, message: Uint8Array): TransactionInstruction {
  const data = new Uint8Array(16 + 64 + 32 + message.length);
  const view = new DataView(data.buffer);
  data[0] = 1;
  view.setUint16(2, 16, true);
  view.setUint16(4, 0xffff, true);
  view.setUint16(6, 80, true);
  view.setUint16(8, 0xffff, true);
  view.setUint16(10, 112, true);
  view.setUint16(12, message.length, true);
  view.setUint16(14, 0xffff, true);
  data.set(signature, 16);
  data.set(operator, 80);
  data.set(message, 112);
  return new TransactionInstruction({
    programId: new PublicKey(KNOWN_SOLANA_PROGRAMS.ed25519),
    keys: [],
    data: Buffer.from(data),
  });
}
