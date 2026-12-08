import { authorizationHash } from "@/lib/message";
import {
  AddressLookupTableAccount,
  Keypair,
  PublicKey,
  SystemProgram,
  Transaction,
  TransactionMessage,
  VersionedTransaction,
  type TransactionInstruction,
} from "@solana/web3.js";
import { solanaProgramGuard } from "@/lib/guards";
import { zeroBytes } from "@/lib/bytes";
import {
  assertAllowedPrograms,
  associatedTokenAddress,
  claimCreatorInstruction,
  claimHolderInstruction,
  closeTokenAccount,
  computeLimit,
  crankInstruction,
  createCoinInstruction,
  ed25519Instruction,
  openHolderInstruction,
  quoteTokenProgram,
  staticLookupAddresses,
  swapInstruction,
  wrapWsol,
  TOKEN_PROGRAM,
  WSOL_MINT,
} from "@/lib/solana/instructions";

export { staticLookupAddresses };

export type BuiltTx = {
  transaction: Transaction;
  versioned: VersionedTransaction | null;
  instructions: TransactionInstruction[];
  lookup: AddressLookupTableAccount | null;
  summary: string[];
  bytes: number;
  fits: boolean;
};

export const PACKET_LIMIT = 1232;
/** Headroom under the packet limit required of a create transaction. */
export const PACKET_MARGIN = 32;
const PACKET = PACKET_LIMIT;

/** Slot value Solana uses for a lookup table that has not been deactivated. */
export const ACTIVE_LOOKUP_SLOT = (1n << 64n) - 1n;

export function packetBytes(tx: Transaction): number {
  if (!tx.recentBlockhash) tx.recentBlockhash = "11111111111111111111111111111111";
  const message = tx.compileMessage();
  return 1 + message.header.numRequiredSignatures * 64 + message.serialize().length;
}

function finish(
  feePayer: PublicKey,
  instructions: TransactionInstruction[],
  tamtryProgram: string,
  summary: string[],
  lookup?: AddressLookupTableAccount,
): BuiltTx {
  assertAllowedPrograms(instructions, tamtryProgram);
  const transaction = new Transaction();
  transaction.feePayer = feePayer;
  transaction.recentBlockhash = "11111111111111111111111111111111";
  for (const ix of instructions) transaction.add(ix);
  let versioned: VersionedTransaction | null = null;
  let bytes = packetBytes(transaction);
  if (lookup) {
    versioned = compileVersioned(feePayer, instructions, lookup, transaction.recentBlockhash);
    bytes = versioned.serialize().length;
  }
  return {
    transaction,
    versioned,
    instructions,
    lookup: lookup ?? null,
    summary,
    bytes,
    fits: bytes <= PACKET,
  };
}

export function assertLookupCovers(table: AddressLookupTableAccount, programId: PublicKey): void {
  if (table.state.deactivationSlot !== ACTIVE_LOOKUP_SLOT) {
    throw new Error("Address lookup table is not active.");
  }
  const have = new Set(table.state.addresses.map((key) => key.toBase58()));
  for (const need of staticLookupAddresses(programId)) {
    if (!have.has(need.toBase58())) throw new Error("Address lookup table is missing a static account.");
  }
}

export function compileVersioned(
  payer: PublicKey,
  instructions: TransactionInstruction[],
  lookup: AddressLookupTableAccount,
  blockhash: string,
): VersionedTransaction {
  const versioned = new VersionedTransaction(
    new TransactionMessage({
      payerKey: payer,
      recentBlockhash: blockhash,
      instructions,
    }).compileToV0Message([lookup]),
  );
  assertResolved(instructions, versioned, lookup, payer);
  return versioned;
}

function assertResolved(
  instructions: TransactionInstruction[],
  versioned: VersionedTransaction,
  lookup: AddressLookupTableAccount,
  payer: PublicKey,
): void {
  const keys = versioned.message.getAccountKeys({ addressLookupTableAccounts: [lookup] });
  const compiled = versioned.message.compiledInstructions;
  if (compiled.length !== instructions.length) throw new Error("Resolved instruction count does not match.");
  for (let i = 0; i < instructions.length; i += 1) {
    const ix = instructions[i];
    const got = compiled[i];
    if (!ix || !got) throw new Error("Resolved instruction is missing.");
    const program = keys.get(got.programIdIndex);
    if (!program || !program.equals(ix.programId)) throw new Error("Resolved program id does not match.");
    if (got.accountKeyIndexes.length !== ix.keys.length) throw new Error("Resolved account count does not match.");
    for (let k = 0; k < ix.keys.length; k += 1) {
      const index = got.accountKeyIndexes[k];
      const meta = ix.keys[k];
      const account = index === undefined ? undefined : keys.get(index);
      if (!account || !meta || !account.equals(meta.pubkey)) throw new Error("Resolved account does not match.");
      if (index === undefined) throw new Error("Resolved account index is missing.");
      if (versioned.message.isAccountSigner(index) !== meta.isSigner && meta.isSigner) {
        throw new Error("Resolved account is not a signer.");
      }
      if (meta.isWritable && !versioned.message.isAccountWritable(index)) {
        throw new Error("Resolved account is not writable.");
      }
      const signerSomewhere = instructions.some((other) => other.keys.some((key) => key.pubkey.equals(account) && key.isSigner));
      const writableSomewhere = account.equals(payer) || instructions.some((other) => other.keys.some((key) => key.pubkey.equals(account) && key.isWritable));
      if (versioned.message.isAccountSigner(index) !== signerSomewhere) throw new Error("Resolved signer flag does not match.");
      if (versioned.message.isAccountWritable(index) !== writableSomewhere) throw new Error("Resolved writable flag does not match.");
    }
  }
}

/** How much SOL still has to be wrapped into the owner's WSOL account. */
export function wsolShortfall(balance: bigint | null, deposit: bigint): { ataExists: boolean; lamports: bigint } {
  if (deposit <= 0n) throw new Error("deposit");
  if (balance === null) return { ataExists: false, lamports: deposit };
  if (balance >= deposit) return { ataExists: true, lamports: 0n };
  return { ataExists: true, lamports: deposit - balance };
}

/** The configured hook program, which must be set and differ from Tamtry. */
function hookProgramOf(hookProgram: string | null, programId: PublicKey): PublicKey {
  if (!hookProgram) throw new Error("The Solana hook program id is not configured.");
  const hook = new PublicKey(hookProgram);
  if (hook.equals(programId)) throw new Error("The hook program must not be the Tamtry program.");
  return hook;
}

export function buildCreateCoinTx(args: {
  configuredProgram: string | null;
  tamtryProgram: string;
  hookProgram: string | null;
  creator: string;
  mint: string;
  quoteMint: string;
  quoteTokenProgram: "spl" | "token2022";
  wrapNative: boolean;
  name: string;
  ticker: string;
  uri: string;
  supplyWhole: bigint;
  quoteDeposit: bigint;
  expiry: bigint;
  nonce: Uint8Array;
  operator: Uint8Array;
  signature: Uint8Array;
  message: Uint8Array;
  lookup?: AddressLookupTableAccount;
}): BuiltTx {
  if (!args.mint.endsWith("tagc")) throw new Error("mint suffix");
  const programId = solanaProgramGuard(args.configuredProgram, args.tamtryProgram);
  const creator = new PublicKey(args.creator);
  const mint = new PublicKey(args.mint);
  const quoteMint = new PublicKey(args.quoteMint);
  const tokenProgram = quoteTokenProgram(args.quoteTokenProgram);
  if (args.message.length < 32) throw new Error("message");
  if (args.lookup) assertLookupCovers(args.lookup, programId);
  const hash = authorizationHash(args.message);
  const summary = [
    "Ed25519 verify of the 32-byte authorization hash, inside this transaction.",
    `create_coin on program ${args.tamtryProgram}.`,
    `Mint ${args.mint} must sign. It is the one-time tagc key, then it is discarded.`,
    `Name ${args.name}, ticker ${args.ticker}, supply ${args.supplyWhole.toString()} whole tokens.`,
    `Deposit ${args.quoteDeposit.toString()} base units of ${args.quoteMint}.`,
    "Mint, freeze, hook, and metadata authorities are revoked in this transaction.",
    "SOL is not wrapped here. A previous transaction funds your own WSOL account, which you can close.",
  ];
  const instructions: TransactionInstruction[] = [
    computeLimit(800_000),
    ed25519Instruction(args.operator, args.signature, hash),
  ];
  if (args.wrapNative && !quoteMint.equals(WSOL_MINT)) throw new Error("wrap requires the WSOL mint");
  instructions.push(
    createCoinInstruction({
      programId,
      hookProgramId: hookProgramOf(args.hookProgram, programId),
      creator,
      mint,
      quoteMint,
      quoteTokenProgram: tokenProgram,
      name: args.name,
      ticker: args.ticker,
      uri: args.uri,
      supplyWhole: args.supplyWhole,
      quoteDeposit: args.quoteDeposit,
      expiry: args.expiry,
      nonce: args.nonce,
    }),
  );
  const built = finish(creator, instructions, args.tamtryProgram, summary, args.lookup);
  if (!args.lookup) {
    built.fits = false;
    built.summary.push(
      `Create uses a v0 transaction and an address lookup table. None was provided. The legacy packet is ${built.bytes} bytes. Signing stays closed.`,
    );
  } else if (!built.fits || built.bytes > PACKET_LIMIT - PACKET_MARGIN) {
    built.fits = false;
    built.summary.push(
      `This packet is ${built.bytes} bytes. Solana allows 1232, and create keeps ${PACKET_MARGIN} bytes of margin. Signing stays closed.`,
    );
  }
  return built;
}

/**
 * Fund the owner's WSOL account only. Nothing here is sent to the launch
 * program. Closing that account later returns every lamport in it, including
 * rent, to the same owner.
 */
export function buildWsolWrapTx(args: {
  tamtryProgram: string;
  owner: string;
  lamports: bigint;
  ataExists: boolean;
}): BuiltTx {
  const owner = new PublicKey(args.owner);
  if (args.lamports <= 0n) throw new Error("lamports");
  const instructions = wrapWsol(owner, args.lamports);
  if (args.ataExists) instructions.shift();
  const ata = associatedTokenAddress(owner, WSOL_MINT, TOKEN_PROGRAM);
  for (const ix of instructions) {
    if (!ix.programId.equals(SystemProgram.programId)) continue;
    const from = ix.keys[0]?.pubkey;
    const to = ix.keys[1]?.pubkey;
    if (!from?.equals(owner) || !to?.equals(ata)) throw new Error("wrap destination");
  }
  return finish(owner, instructions, args.tamtryProgram, [
    args.ataExists ? "Your WSOL account already exists." : "Create your WSOL account. You pay the rent.",
    `Transfer ${args.lamports.toString()} lamports from this wallet into that account, then sync it.`,
    "The launch program is not in this transaction.",
    "If create_coin does not land, close the WSOL account. The SOL comes back to this wallet.",
  ]);
}

/** Close the owner's WSOL account. The destination is that same owner. */
export function buildWsolCloseTx(args: { tamtryProgram: string; owner: string }): BuiltTx {
  const owner = new PublicKey(args.owner);
  const ix = closeTokenAccount(owner, WSOL_MINT, TOKEN_PROGRAM);
  const destination = ix.keys[1]?.pubkey;
  if (!destination || !destination.equals(owner)) throw new Error("close destination");
  return finish(owner, [ix], args.tamtryProgram, [
    "Close your WSOL account.",
    "The full balance, including any SOL you already held as WSOL, returns to this wallet.",
    "No other destination is set.",
  ]);
}

/**
 * Signs with the one-time mint key and wipes the bytes. This is the tagc
 * mint signer from SPEC, not a wallet seed. There is no field that asks a
 * person to type a seed phrase.
 */
export function partialSignMint(tx: Transaction | VersionedTransaction, secret: Uint8Array): void {
  const copy = new Uint8Array(secret);
  zeroBytes(secret);
  try {
    const key = copy.length === 64 ? Keypair.fromSecretKey(copy) : Keypair.fromSeed(copy);
    if (!key.publicKey.toBase58().endsWith("tagc")) throw new Error("mint suffix");
    if (tx instanceof VersionedTransaction) tx.sign([key]);
    else tx.partialSign(key);
    key.secretKey.fill(0);
  } finally {
    zeroBytes(copy);
  }
}

export function buildSwapTx(args: {
  configuredProgram: string | null;
  tamtryProgram: string;
  hookProgram: string | null;
  user: string;
  mint: string;
  quoteMint: string;
  quoteTokenProgram: "spl" | "token2022";
  wrapNative: boolean;
  side: "buy" | "sell";
  amountIn: bigint;
  minOut: bigint;
  holderExists: boolean;
  lookup?: AddressLookupTableAccount;
}): BuiltTx {
  const programId = solanaProgramGuard(args.configuredProgram, args.tamtryProgram);
  const user = new PublicKey(args.user);
  const mint = new PublicKey(args.mint);
  const quoteMint = new PublicKey(args.quoteMint);
  const tokenProgram = quoteTokenProgram(args.quoteTokenProgram);
  const instructions: TransactionInstruction[] = [computeLimit(400_000)];
  const summary = [
    `${args.side === "buy" ? "Buy" : "Sell"} on program ${args.tamtryProgram}.`,
    `Amount in ${args.amountIn.toString()} base units. Minimum out ${args.minOut.toString()}.`,
    "The pool takes a 3% fee from the pair asset. 97% follows the constant product.",
  ];
  if (!args.holderExists) {
    instructions.push(openHolderInstruction(programId, user, mint, user));
    summary.unshift("open_holder for your wallet. A first receipt starts a neutral hold record. You pay the rent.");
  }
  if (args.wrapNative && args.side === "buy") {
    if (!quoteMint.equals(WSOL_MINT)) throw new Error("wrap requires the WSOL mint");
    instructions.push(...wrapWsol(user, args.amountIn));
    summary.push("Wrap SOL into WSOL in this same transaction, before the buy.");
  }
  instructions.push(
    swapInstruction({
      programId,
      hookProgramId: hookProgramOf(args.hookProgram, programId),
      user,
      mint,
      quoteMint,
      quoteTokenProgram: tokenProgram,
      side: args.side,
      amountIn: args.amountIn,
      minOut: args.minOut,
    }),
  );
  return finish(user, instructions, args.tamtryProgram, summary, args.lookup);
}

export function buildClaimHolderTx(args: {
  configuredProgram: string | null;
  tamtryProgram: string;
  user: string;
  mint: string;
  quoteMint: string;
  quoteTokenProgram: "spl" | "token2022";
}): BuiltTx {
  const user = new PublicKey(args.user);
  const ix = claimHolderInstruction({
    programId: solanaProgramGuard(args.configuredProgram, args.tamtryProgram),
    user,
    mint: new PublicKey(args.mint),
    quoteMint: new PublicKey(args.quoteMint),
    quoteTokenProgram: quoteTokenProgram(args.quoteTokenProgram),
  });
  return finish(user, [computeLimit(200_000), ix], args.tamtryProgram, [
    "claim_holder. Pulls only this wallet's settled holder share of the pair asset.",
  ]);
}

export function buildClaimCreatorTx(args: {
  configuredProgram: string | null;
  tamtryProgram: string;
  creator: string;
  mint: string;
  quoteMint: string;
  quoteTokenProgram: "spl" | "token2022";
}): BuiltTx {
  const creator = new PublicKey(args.creator);
  const ix = claimCreatorInstruction({
    programId: solanaProgramGuard(args.configuredProgram, args.tamtryProgram),
    creator,
    mint: new PublicKey(args.mint),
    quoteMint: new PublicKey(args.quoteMint),
    quoteTokenProgram: quoteTokenProgram(args.quoteTokenProgram),
  });
  return finish(creator, [computeLimit(200_000), ix], args.tamtryProgram, [
    "claim_creator. Pulls the 20% dev share recorded for the creator wallet at launch.",
  ]);
}

export function buildCrankTx(args: {
  configuredProgram: string | null;
  tamtryProgram: string;
  cranker: string;
  mint: string;
  quoteMint: string;
  quoteTokenProgram: "spl" | "token2022";
  maxIn: bigint;
  minOut: bigint;
}): BuiltTx {
  if (args.maxIn <= 0n) throw new Error("max in");
  const cranker = new PublicKey(args.cranker);
  const ix = crankInstruction({
    programId: solanaProgramGuard(args.configuredProgram, args.tamtryProgram),
    cranker,
    mint: new PublicKey(args.mint),
    quoteMint: new PublicKey(args.quoteMint),
    quoteTokenProgram: quoteTokenProgram(args.quoteTokenProgram),
    maxIn: args.maxIn,
    minOut: args.minOut,
  });
  return finish(cranker, [computeLimit(400_000), ix], args.tamtryProgram, [
    `crank_buyback spends min(max in ${args.maxIn.toString()}, chest balance, 1% of the pair reserve) of the pair asset. One crank per 600 seconds per pool.`,
    `It must buy at least ${args.minOut.toString()} base units, then burns them. No 3% fee.`,
  ]);
}
