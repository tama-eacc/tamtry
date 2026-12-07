/**
 * Print the static addresses for the create_coin address lookup table,
 * and the solana CLI commands that would create it.
 *
 * This script does not connect to a cluster, does not sign, and does not
 * send. Do not point it at a key file. Creating the table is an operator
 * action outside this repository.
 *
 * Usage, from web/:
 *   node scripts/print-address-lookup-table.mjs <PROGRAM_ID>
 */
import { PublicKey, SystemProgram } from "@solana/web3.js";

const TOKEN = new PublicKey("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
const TOKEN_2022 = new PublicKey("TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb");
const ASSOCIATED = new PublicKey("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL");
const ED25519 = new PublicKey("Ed25519SigVerify111111111111111111111111111");
const COMPUTE = new PublicKey("ComputeBudget111111111111111111111111111111");
const INSTRUCTIONS = new PublicKey("Sysvar1nstructions1111111111111111111111111");
const WSOL = new PublicKey("So11111111111111111111111111111111111111112");

export function staticLookupAddresses(programId) {
  const program = programId instanceof PublicKey ? programId : new PublicKey(programId);
  const config = PublicKey.findProgramAddressSync([Buffer.from("config")], program)[0];
  const wsolQuote = PublicKey.findProgramAddressSync([Buffer.from("quote"), WSOL.toBuffer()], program)[0];
  return [
    SystemProgram.programId,
    TOKEN,
    TOKEN_2022,
    ASSOCIATED,
    ED25519,
    COMPUTE,
    INSTRUCTIONS,
    config,
    WSOL,
    wsolQuote,
  ];
}

function refuseKeyMaterial(argv) {
  for (const arg of argv) {
    if (arg.includes("keys/") || arg.startsWith("--keypair") || arg.endsWith(".json")) {
      console.error("This script does not read key files.");
      process.exit(1);
    }
  }
}

function main() {
  refuseKeyMaterial(process.argv.slice(2));
  const programArg = process.argv[2];
  if (!programArg || programArg.startsWith("-")) {
    console.error("usage: node scripts/print-address-lookup-table.mjs <PROGRAM_ID>");
    console.error("Prints addresses and CLI commands. Does not connect or sign.");
    process.exit(1);
  }
  let addresses;
  try {
    addresses = staticLookupAddresses(programArg);
  } catch {
    console.error("Program id is not a Solana address.");
    process.exit(1);
  }
  console.log("This script does not connect or sign.");
  console.log("Static lookup addresses. The Tamtry program id is not included;");
  console.log("it stays in the signed message.");
  for (const key of addresses) console.log(key.toBase58());
  console.log("");
  console.log("Commands to run yourself. This repo does not run them.");
  console.log("Use a multisig or hardware wallet as the authority until the table is frozen.");
  console.log("solana address-lookup-table create --authority <AUTHORITY>");
  const list = addresses.map((key) => key.toBase58()).join(" ");
  console.log(`solana address-lookup-table extend <TABLE> --addresses ${list}`);
  console.log("solana address-lookup-table freeze <TABLE>");
  console.log("Freeze only after every address above is on the table. Freeze removes the authority.");
  console.log("Put the table address in NEXT_PUBLIC_SOLANA_ADDRESS_LOOKUP_TABLE.");
}

if (process.argv[1] && process.argv[1].endsWith("print-address-lookup-table.mjs")) {
  main();
}
