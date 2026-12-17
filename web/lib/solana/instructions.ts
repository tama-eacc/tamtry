import { sha256 } from "@noble/hashes/sha2.js";
import {
  ComputeBudgetProgram,
  PublicKey,
  SystemProgram,
  TransactionInstruction,
} from "@solana/web3.js";
import { KNOWN_SOLANA_PROGRAMS, allowedInstructionPrograms } from "@/lib/address";
import { ascii, concatBytes, i64le, u32le, u64le } from "@/lib/bytes";

export const TOKEN_PROGRAM = new PublicKey(KNOWN_SOLANA_PROGRAMS.token);
export const TOKEN_2022 = new PublicKey(KNOWN_SOLANA_PROGRAMS.token2022);
export const ASSOCIATED_TOKEN = new PublicKey(KNOWN_SOLANA_PROGRAMS.associatedToken);
export const WSOL_MINT = new PublicKey(KNOWN_SOLANA_PROGRAMS.wsol);
export const INSTRUCTIONS_SYSVAR = new PublicKey(KNOWN_SOLANA_PROGRAMS.instructions);

const DISC: Record<string, string> = {
  create_coin: "d0552225ebb66f4e",
  swap: "f8c69e91e17587c8",
  claim_holder: "9bc8353867160ca1",
  claim_creator: "e7f0c5f9f40a153b",
  crank_buyback: "25d7018b930563c6",
  open_holder: "8ad2d39f8cac1c41",
};

export function anchorDiscriminator(name: string): Uint8Array {
  const hash = sha256(new TextEncoder().encode(`global:${name}`));
  return hash.slice(0, 8);
}

export function frozenDiscriminator(name: keyof typeof DISC): Uint8Array {
  const hex = DISC[name] ?? "";
  const out = new Uint8Array(8);
  for (let i = 0; i < 8; i += 1) {
    out[i] = Number.parseInt(hex.slice(i * 2, i * 2 + 2), 16);
  }
  return out;
}

function borshString(value: string): Uint8Array {
  const raw = ascii(value);
  return concatBytes([u32le(raw.length), raw]);
}

export function findPda(program: PublicKey, seeds: Uint8Array[]): PublicKey {
  return PublicKey.findProgramAddressSync(seeds, program)[0];
}

export function associatedTokenAddress(owner: PublicKey, mint: PublicKey, tokenProgram: PublicKey): PublicKey {
  return findPda(ASSOCIATED_TOKEN, [owner.toBuffer(), tokenProgram.toBuffer(), mint.toBuffer()]);
}

/**
 * One ed25519 signature over a 32-byte hash. Offsets are fixed and every
 * instruction index is `u16::MAX` (this instruction). The program rejects
 * any other layout.
 */
export function ed25519Instruction(operator: Uint8Array, signature: Uint8Array, hash: Uint8Array): TransactionInstruction {
  if (operator.length !== 32 || signature.length !== 64 || hash.length !== 32) throw new Error("ed25519");
  const data = new Uint8Array(144);
  const view = new DataView(data.buffer);
  data[0] = 1;
  view.setUint16(2, 16, true);
  view.setUint16(4, 0xffff, true);
  view.setUint16(6, 80, true);
  view.setUint16(8, 0xffff, true);
  view.setUint16(10, 112, true);
  view.setUint16(12, 32, true);
  view.setUint16(14, 0xffff, true);
  data.set(signature, 16);
  data.set(operator, 80);
  data.set(hash, 112);
  return new TransactionInstruction({
    programId: new PublicKey(KNOWN_SOLANA_PROGRAMS.ed25519),
    keys: [],
    data: Buffer.from(data),
  });
}

/** Same acceptance rule as `ed25519_authorizes` in the Solana program. */
export function ed25519Authorizes(data: Uint8Array, operator: Uint8Array, hash: Uint8Array): boolean {
  if (data.length !== 144 || operator.length !== 32 || hash.length !== 32) return false;
  if (data[0] !== 1 || data[1] !== 0) return false;
  if (u16(data, 2) !== 16 || u16(data, 4) !== 0xffff) return false;
  if (u16(data, 6) !== 80 || u16(data, 8) !== 0xffff) return false;
  if (u16(data, 10) !== 112 || u16(data, 12) !== 32 || u16(data, 14) !== 0xffff) return false;
  return bytesEq(data.slice(80, 112), operator) && bytesEq(data.slice(112, 144), hash);
}

/**
 * Addresses for the create lookup table. They do not change per launch.
 * The Tamtry program id is omitted on purpose: it stays in the signed message.
 * web3.js also keeps every invoked program id in the message, so the Token,
 * System, ed25519, and compute-budget addresses are present for a future
 * compiler and are not what makes this packet fit today. The instructions
 * sysvar, config PDA, WSOL mint, and WSOL quote entry are loaded from the table.
 */
export function staticLookupAddresses(programId: PublicKey): PublicKey[] {
  return [
    SystemProgram.programId,
    TOKEN_PROGRAM,
    TOKEN_2022,
    ASSOCIATED_TOKEN,
    new PublicKey(KNOWN_SOLANA_PROGRAMS.ed25519),
    new PublicKey(KNOWN_SOLANA_PROGRAMS.computeBudget),
    INSTRUCTIONS_SYSVAR,
    findPda(programId, [ascii("config")]),
    WSOL_MINT,
    findPda(programId, [ascii("quote"), WSOL_MINT.toBuffer()]),
  ];
}

/** SPL Token `CloseAccount` (index 9). Destination is the owner. */
export function closeTokenAccount(owner: PublicKey, mint: PublicKey, tokenProgram: PublicKey): TransactionInstruction {
  const ata = associatedTokenAddress(owner, mint, tokenProgram);
  return new TransactionInstruction({
    programId: tokenProgram,
    keys: [
      { pubkey: ata, isSigner: false, isWritable: true },
      { pubkey: owner, isSigner: false, isWritable: true },
      { pubkey: owner, isSigner: true, isWritable: false },
    ],
    data: Buffer.from([9]),
  });
}

export function splTokenAmount(data: Uint8Array): bigint {
  if (data.length < 72) throw new Error("token account");
  return new DataView(data.buffer, data.byteOffset, data.byteLength).getBigUint64(64, true);
}

/**
 * An existing WSOL account must be this wallet's initialized native WSOL
 * account, with no delegate and no close authority except the owner.
 * Otherwise wrapping would put SOL where someone else can take it.
 */
export function wsolAccountProblem(data: Uint8Array, owner: Uint8Array): string | null {
  if (data.length < 165 || owner.length !== 32) {
    return "This WSOL account is not an initialized token account. Close it from a wallet that can, then try again. Nothing was wrapped.";
  }
  const view = new DataView(data.buffer, data.byteOffset, data.byteLength);
  if (!bytesEq(data.slice(0, 32), WSOL_MINT.toBytes())) {
    return "This account's mint is not WSOL. Nothing was wrapped.";
  }
  if (!bytesEq(data.slice(32, 64), owner)) {
    return "This WSOL account is owned by a different wallet. Nothing was wrapped.";
  }
  const state = data[108];
  if (state !== 1) {
    return "This WSOL account is not initialized. Close it if you can, then wrap into a fresh account. Nothing was wrapped.";
  }
  if (view.getUint32(109, true) !== 1) {
    return "This WSOL account is not marked as native SOL. Nothing was wrapped.";
  }
  const delegateTag = view.getUint32(72, true);
  if (delegateTag !== 0) {
    return "A delegate is set on your WSOL account. Revoke that delegate in your wallet, then wrap again. Nothing was wrapped.";
  }
  const closeTag = view.getUint32(129, true);
  if (closeTag !== 0) {
    const closeAuthority = data.slice(133, 165);
    if (closeAuthority.length !== 32 || !bytesEq(closeAuthority, owner)) {
      return "The close authority on your WSOL account is not this wallet. That authority has to clear it, or close the account, before you wrap. Nothing was wrapped.";
    }
  }
  return null;
}

function u16(data: Uint8Array, offset: number): number {
  return (data[offset] ?? 0) | ((data[offset + 1] ?? 0) << 8);
}

function bytesEq(a: Uint8Array, b: Uint8Array): boolean {
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i += 1) if (a[i] !== b[i]) return false;
  return true;
}

export function computeLimit(units: number): TransactionInstruction {
  return ComputeBudgetProgram.setComputeUnitLimit({ units });
}

/** CreateIdempotent associated-token instruction. Data byte is 1. No rent sysvar. */
export function createAtaIdempotent(payer: PublicKey, owner: PublicKey, mint: PublicKey, tokenProgram: PublicKey): TransactionInstruction {
  const ata = associatedTokenAddress(owner, mint, tokenProgram);
  return new TransactionInstruction({
    programId: ASSOCIATED_TOKEN,
    keys: [
      { pubkey: payer, isSigner: true, isWritable: true },
      { pubkey: ata, isSigner: false, isWritable: true },
      { pubkey: owner, isSigner: false, isWritable: false },
      { pubkey: mint, isSigner: false, isWritable: false },
      { pubkey: SystemProgram.programId, isSigner: false, isWritable: false },
      { pubkey: tokenProgram, isSigner: false, isWritable: false },
    ],
    data: Buffer.from([1]),
  });
}

/** SPL Token `SyncNative`. Instruction index 17. */
export function syncNative(account: PublicKey, tokenProgram: PublicKey): TransactionInstruction {
  return new TransactionInstruction({
    programId: tokenProgram,
    keys: [{ pubkey: account, isSigner: false, isWritable: true }],
    data: Buffer.from([17]),
  });
}

export function wrapWsol(payer: PublicKey, lamports: bigint): TransactionInstruction[] {
  if (lamports <= 0n || lamports > 0xffff_ffff_ffff_ffffn) throw new Error("lamports");
  const ata = associatedTokenAddress(payer, WSOL_MINT, TOKEN_PROGRAM);
  return [
    createAtaIdempotent(payer, payer, WSOL_MINT, TOKEN_PROGRAM),
    SystemProgram.transfer({
      fromPubkey: payer,
      toPubkey: ata,
      lamports,
    }),
    syncNative(ata, TOKEN_PROGRAM),
  ];
}

/** The separate hook program's validation account for `mint`. */
export function extraMetasAddress(hookProgramId: PublicKey, mint: PublicKey): PublicKey {
  return findPda(hookProgramId, [ascii("extra-account-metas"), mint.toBuffer()]);
}

/** The hook program's signer PDA. It is listed in every transfer's extra accounts. */
export function hookAuthorityAddress(hookProgramId: PublicKey): PublicKey {
  return findPda(hookProgramId, [ascii("hook-authority")]);
}

export type CreateCoinArgs = {
  programId: PublicKey;
  /** The separate Token-2022 transfer-hook program the mint names. */
  hookProgramId: PublicKey;
  creator: PublicKey;
  mint: PublicKey;
  quoteMint: PublicKey;
  quoteTokenProgram: PublicKey;
  name: string;
  ticker: string;
  uri: string;
  supplyWhole: bigint;
  quoteDeposit: bigint;
  expiry: bigint;
  nonce: Uint8Array;
};

export function createCoinInstruction(args: CreateCoinArgs): TransactionInstruction {
  const program = args.programId;
  const mint = args.mint;
  const nameSeed = ascii(args.name);
  const tickerSeed = ascii(args.ticker);
  const config = findPda(program, [ascii("config")]);
  const quoteEntry = findPda(program, [ascii("quote"), args.quoteMint.toBuffer()]);
  if (args.hookProgramId.equals(program)) throw new Error("hook program");
  const extra = extraMetasAddress(args.hookProgramId, mint);
  const pool = findPda(program, [ascii("pool"), mint.toBuffer()]);
  const coinVault = associatedTokenAddress(pool, mint, TOKEN_2022);
  const quoteVault = associatedTokenAddress(pool, args.quoteMint, args.quoteTokenProgram);
  const creatorQuote = associatedTokenAddress(args.creator, args.quoteMint, args.quoteTokenProgram);
  if (args.nonce.length !== 32) throw new Error("nonce");
  const cooldown = findPda(program, [ascii("cooldown"), nameSeed, tickerSeed]);
  const nonce = findPda(program, [ascii("nonce"), args.nonce]);
  const data = concatBytes([
    anchorDiscriminator("create_coin"),
    borshString(args.name),
    borshString(args.ticker),
    borshString(args.uri),
    u64le(args.supplyWhole),
    u64le(args.quoteDeposit),
    i64le(args.expiry),
    args.nonce,
  ]);
  return new TransactionInstruction({
    programId: program,
    keys: [
      { pubkey: args.creator, isSigner: true, isWritable: true },
      { pubkey: config, isSigner: false, isWritable: false },
      { pubkey: quoteEntry, isSigner: false, isWritable: false },
      { pubkey: args.quoteMint, isSigner: false, isWritable: false },
      { pubkey: args.hookProgramId, isSigner: false, isWritable: false },
      { pubkey: mint, isSigner: true, isWritable: true },
      { pubkey: extra, isSigner: false, isWritable: true },
      { pubkey: pool, isSigner: false, isWritable: true },
      { pubkey: coinVault, isSigner: false, isWritable: true },
      { pubkey: quoteVault, isSigner: false, isWritable: true },
      { pubkey: creatorQuote, isSigner: false, isWritable: true },
      { pubkey: cooldown, isSigner: false, isWritable: true },
      { pubkey: nonce, isSigner: false, isWritable: true },
      { pubkey: TOKEN_2022, isSigner: false, isWritable: false },
      { pubkey: args.quoteTokenProgram, isSigner: false, isWritable: false },
      { pubkey: ASSOCIATED_TOKEN, isSigner: false, isWritable: false },
      { pubkey: SystemProgram.programId, isSigner: false, isWritable: false },
      { pubkey: INSTRUCTIONS_SYSVAR, isSigner: false, isWritable: false },
    ],
    data: Buffer.from(data),
  });
}

export function openHolderInstruction(programId: PublicKey, payer: PublicKey, mint: PublicKey, owner: PublicKey): TransactionInstruction {
  const pool = findPda(programId, [ascii("pool"), mint.toBuffer()]);
  const holder = findPda(programId, [ascii("holder"), mint.toBuffer(), owner.toBuffer()]);
  const data = concatBytes([anchorDiscriminator("open_holder"), owner.toBuffer()]);
  return new TransactionInstruction({
    programId,
    keys: [
      { pubkey: payer, isSigner: true, isWritable: true },
      { pubkey: pool, isSigner: false, isWritable: false },
      { pubkey: mint, isSigner: false, isWritable: false },
      { pubkey: holder, isSigner: false, isWritable: true },
      { pubkey: SystemProgram.programId, isSigner: false, isWritable: false },
    ],
    data: Buffer.from(data),
  });
}

export function swapInstruction(args: {
  programId: PublicKey;
  hookProgramId: PublicKey;
  user: PublicKey;
  mint: PublicKey;
  quoteMint: PublicKey;
  quoteTokenProgram: PublicKey;
  side: "buy" | "sell";
  amountIn: bigint;
  minOut: bigint;
}): TransactionInstruction {
  const pool = findPda(args.programId, [ascii("pool"), args.mint.toBuffer()]);
  const coinVault = associatedTokenAddress(pool, args.mint, TOKEN_2022);
  const quoteVault = associatedTokenAddress(pool, args.quoteMint, args.quoteTokenProgram);
  const userCoin = associatedTokenAddress(args.user, args.mint, TOKEN_2022);
  const userQuote = associatedTokenAddress(args.user, args.quoteMint, args.quoteTokenProgram);
  const holder = findPda(args.programId, [ascii("holder"), args.mint.toBuffer(), args.user.toBuffer()]);
  const vaultHolder = findPda(args.programId, [ascii("holder"), args.mint.toBuffer(), pool.toBuffer()]);
  if (args.hookProgramId.equals(args.programId)) throw new Error("hook program");
  const extra = extraMetasAddress(args.hookProgramId, args.mint);
  const config = findPda(args.programId, [ascii("config")]);
  const side = args.side === "buy" ? 0 : 1;
  const data = concatBytes([
    anchorDiscriminator("swap"),
    Uint8Array.of(side),
    u64le(args.amountIn),
    u64le(args.minOut),
  ]);
  return new TransactionInstruction({
    programId: args.programId,
    keys: [
      { pubkey: args.user, isSigner: true, isWritable: true },
      { pubkey: pool, isSigner: false, isWritable: true },
      { pubkey: args.mint, isSigner: false, isWritable: false },
      { pubkey: args.quoteMint, isSigner: false, isWritable: false },
      { pubkey: coinVault, isSigner: false, isWritable: true },
      { pubkey: quoteVault, isSigner: false, isWritable: true },
      { pubkey: userCoin, isSigner: false, isWritable: true },
      { pubkey: userQuote, isSigner: false, isWritable: true },
      { pubkey: holder, isSigner: false, isWritable: true },
      { pubkey: vaultHolder, isSigner: false, isWritable: true },
      { pubkey: extra, isSigner: false, isWritable: false },
      { pubkey: args.hookProgramId, isSigner: false, isWritable: false },
      { pubkey: hookAuthorityAddress(args.hookProgramId), isSigner: false, isWritable: false },
      { pubkey: args.programId, isSigner: false, isWritable: false },
      { pubkey: TOKEN_2022, isSigner: false, isWritable: false },
      { pubkey: args.quoteTokenProgram, isSigner: false, isWritable: false },
      { pubkey: ASSOCIATED_TOKEN, isSigner: false, isWritable: false },
      { pubkey: SystemProgram.programId, isSigner: false, isWritable: false },
      { pubkey: config, isSigner: false, isWritable: false },
    ],
    data: Buffer.from(data),
  });
}

export function claimHolderInstruction(args: {
  programId: PublicKey;
  user: PublicKey;
  mint: PublicKey;
  quoteMint: PublicKey;
  quoteTokenProgram: PublicKey;
}): TransactionInstruction {
  const pool = findPda(args.programId, [ascii("pool"), args.mint.toBuffer()]);
  const coinVault = associatedTokenAddress(pool, args.mint, TOKEN_2022);
  const quoteVault = associatedTokenAddress(pool, args.quoteMint, args.quoteTokenProgram);
  const userCoin = associatedTokenAddress(args.user, args.mint, TOKEN_2022);
  const userQuote = associatedTokenAddress(args.user, args.quoteMint, args.quoteTokenProgram);
  const holder = findPda(args.programId, [ascii("holder"), args.mint.toBuffer(), args.user.toBuffer()]);
  return new TransactionInstruction({
    programId: args.programId,
    keys: [
      { pubkey: args.user, isSigner: true, isWritable: true },
      { pubkey: pool, isSigner: false, isWritable: true },
      { pubkey: args.mint, isSigner: false, isWritable: false },
      { pubkey: args.quoteMint, isSigner: false, isWritable: false },
      { pubkey: coinVault, isSigner: false, isWritable: false },
      { pubkey: quoteVault, isSigner: false, isWritable: true },
      { pubkey: userCoin, isSigner: false, isWritable: false },
      { pubkey: userQuote, isSigner: false, isWritable: true },
      { pubkey: holder, isSigner: false, isWritable: true },
      { pubkey: TOKEN_2022, isSigner: false, isWritable: false },
      { pubkey: args.quoteTokenProgram, isSigner: false, isWritable: false },
      { pubkey: ASSOCIATED_TOKEN, isSigner: false, isWritable: false },
      { pubkey: SystemProgram.programId, isSigner: false, isWritable: false },
    ],
    data: Buffer.from(anchorDiscriminator("claim_holder")),
  });
}

export function claimCreatorInstruction(args: {
  programId: PublicKey;
  creator: PublicKey;
  mint: PublicKey;
  quoteMint: PublicKey;
  quoteTokenProgram: PublicKey;
}): TransactionInstruction {
  const pool = findPda(args.programId, [ascii("pool"), args.mint.toBuffer()]);
  const coinVault = associatedTokenAddress(pool, args.mint, TOKEN_2022);
  const quoteVault = associatedTokenAddress(pool, args.quoteMint, args.quoteTokenProgram);
  const creatorQuote = associatedTokenAddress(args.creator, args.quoteMint, args.quoteTokenProgram);
  return new TransactionInstruction({
    programId: args.programId,
    keys: [
      { pubkey: args.creator, isSigner: true, isWritable: true },
      { pubkey: pool, isSigner: false, isWritable: true },
      { pubkey: args.mint, isSigner: false, isWritable: false },
      { pubkey: args.quoteMint, isSigner: false, isWritable: false },
      { pubkey: coinVault, isSigner: false, isWritable: false },
      { pubkey: quoteVault, isSigner: false, isWritable: true },
      { pubkey: creatorQuote, isSigner: false, isWritable: true },
      { pubkey: TOKEN_2022, isSigner: false, isWritable: false },
      { pubkey: args.quoteTokenProgram, isSigner: false, isWritable: false },
      { pubkey: ASSOCIATED_TOKEN, isSigner: false, isWritable: false },
      { pubkey: SystemProgram.programId, isSigner: false, isWritable: false },
    ],
    data: Buffer.from(anchorDiscriminator("claim_creator")),
  });
}

export function crankInstruction(args: {
  programId: PublicKey;
  cranker: PublicKey;
  mint: PublicKey;
  quoteMint: PublicKey;
  quoteTokenProgram: PublicKey;
  maxIn: bigint;
  minOut: bigint;
}): TransactionInstruction {
  const pool = findPda(args.programId, [ascii("pool"), args.mint.toBuffer()]);
  const coinVault = associatedTokenAddress(pool, args.mint, TOKEN_2022);
  const quoteVault = associatedTokenAddress(pool, args.quoteMint, args.quoteTokenProgram);
  const data = concatBytes([anchorDiscriminator("crank_buyback"), u64le(args.maxIn), u64le(args.minOut)]);
  return new TransactionInstruction({
    programId: args.programId,
    keys: [
      { pubkey: args.cranker, isSigner: true, isWritable: false },
      { pubkey: pool, isSigner: false, isWritable: true },
      { pubkey: args.mint, isSigner: false, isWritable: true },
      { pubkey: args.quoteMint, isSigner: false, isWritable: false },
      { pubkey: coinVault, isSigner: false, isWritable: true },
      { pubkey: quoteVault, isSigner: false, isWritable: true },
      { pubkey: TOKEN_2022, isSigner: false, isWritable: false },
      { pubkey: args.quoteTokenProgram, isSigner: false, isWritable: false },
    ],
    data: Buffer.from(data),
  });
}

export function assertAllowedPrograms(instructions: TransactionInstruction[], tamtryProgram: string): void {
  const allow = allowedInstructionPrograms(tamtryProgram);
  for (const ix of instructions) {
    const id = ix.programId.toBase58();
    if (!allow.has(id)) throw new Error("instruction program is not on the allowlist");
  }
}

export function quoteTokenProgram(kind: "spl" | "token2022"): PublicKey {
  return kind === "token2022" ? TOKEN_2022 : TOKEN_PROGRAM;
}
