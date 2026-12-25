import { getPublicKey, hashes, keygen } from "@noble/ed25519";
import { sha512 } from "@noble/hashes/sha2.js";
import bs58 from "bs58";

let hashReady = false;

function ensureHash(): void {
  if (hashReady) return;
  hashes.sha512 = sha512;
  hashReady = true;
}

/** Visual suffix only. The program id is the real check. Optional vanity, not a launch requirement. */
export function isTagcAddress(address: string): boolean {
  return address.endsWith("tagc");
}

/** Recompute the address from a 32-byte seed. Used to check a worker message. */
export function addressForSeed(seed: Uint8Array): string {
  ensureHash();
  if (seed.length !== 32) throw new Error("seed");
  return bs58.encode(getPublicKey(seed));
}

/**
 * One ed25519 keypair. The caller must zero `seed` when it is finished with it.
 * This does not store the key and does not send it anywhere.
 */
export function grindTagcCandidate(): { address: string; seed: Uint8Array } {
  ensureHash();
  const keys = keygen();
  const address = bs58.encode(keys.publicKey);
  const seed = new Uint8Array(keys.secretKey);
  keys.secretKey.fill(0);
  return { address, seed };
}
