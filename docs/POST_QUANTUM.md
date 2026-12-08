# Post-quantum security notes

> **UNAUDITED.** This is an engineering note about the code in this repository, written on 2026-12-07. It is not a security guarantee, and it does not claim that Tamtry is "quantum-proof". It is not. Read it together with [SPEC.md](../SPEC.md), [THREAT_MODEL.md](../THREAT_MODEL.md) and [SECURITY.md](../SECURITY.md). The post-quantum landscape moves quickly: every roadmap cited below was checked on the date above and may have changed since.

## Summary

* Tamtry authorizes every launch with an **elliptic-curve signature** made by an operator key: ed25519 on Solana, secp256k1 ECDSA (EIP-712) on each EVM chain. Users sign their own transactions with their chain's native wallet keys. A cryptographically relevant quantum computer (CRQC) running Shor's algorithm would break all of these.
* Tamtry does **not** control the signature scheme of Solana or of any EVM chain. User wallets, and any multisig owner keys, are protected only as well as the chain protects them.
* The **hash functions** in use (SHA-256 on Solana, keccak-256 on EVM) are not broken by known quantum algorithms. Grover's algorithm gives at most a square-root speedup on preimage search, and 256-bit outputs remain adequate.
* Tamtry has **no post-quantum signature support today** and this repository does not implement one. What exists is operator key-replacement tooling on both chains, short authorization lifetimes, replay protection, and a multisig, all of which limit damage from ordinary key compromise. **None of them is a defense against a quantum attacker who can derive a key from its public key.**
* The sensible near-term step is operational: use hybrid post-quantum TLS where it is available, and keep the migration path in this note up to date.

## 1. Threat model

### 1.1 What a CRQC changes

* **Shor's algorithm** ([Shor 1994](https://arxiv.org/abs/quant-ph/9508027)) solves the discrete logarithm problem in polynomial time on a large enough fault-tolerant quantum computer. That breaks ed25519 and secp256k1 ECDSA: the private key can be computed from the public key. RSA and finite-field Diffie-Hellman fall to the same algorithm.
* **Grover's algorithm** ([Grover 1996](https://arxiv.org/abs/quant-ph/9605043)) gives a quadratic speedup for unstructured search. Against a 256-bit hash this reduces preimage resistance from about 2^256 to about 2^128 quantum operations in the idealized model, which is still far out of reach. NIST's [post-quantum FAQ](https://csrc.nist.gov/projects/post-quantum-cryptography/faqs) explains why real-world Grover attacks are expected to give little practical advantage, because the search does not parallelize well. SHA-256 and keccak-256 are therefore adequate. Symmetric ciphers with 128-bit or larger keys (for example AES-GCM in TLS) are likewise not the weak point.
* **Timing is uncertain.** No CRQC exists today. Estimates of when one might appear differ widely and have been moving. For example, Anza's [April 2026 analysis](https://www.anza.xyz/blog/securing-solana-against-a-powerful-quantum-adversary) puts a 3-5% chance on a machine able to break 256-bit elliptic-curve discrete logs within five years, and the Ethereum Foundation [plans for the possibility](https://blog.ethereum.org/2026/09/07/protocol-priorities) of Q-day as early as 2030 while saying most credible estimates are later. This document treats the risk as real but not imminent.

### 1.2 Where Tamtry uses elliptic-curve signatures

| Key | Scheme | Where it is verified | What a forged signature would allow |
|---|---|---|---|
| Solana operator | ed25519 over a 32-byte SHA-256 authorization hash | Solana's ed25519 verification instruction, checked by `create_coin` | Authorizing launches the server never approved (wrong parameters, bypassing the server's checks). Per [SPEC.md](../SPEC.md) the operator cannot withdraw vaults or release liquidity. |
| EVM operator (one EOA per chain) | secp256k1 ECDSA over an EIP-712 digest | `TamtryFactory.createCoin` via OpenZeppelin `SignatureChecker` | Same as above, for that chain only. A key from one chain does not authorize another. |
| Fee multisig and Ownable owner (EVM, Safe or equivalent) | each owner key is secp256k1 | The multisig contract | Control of fee withdrawal, the quote allowlist, and operator rotation. |
| Solana `multisig` signer | ed25519 (or whatever the chosen multisig program uses) | Solana runtime | Same as above, on Solana. |
| Creators, traders, holders | the wallet's chain-native key | The chain itself | Theft from the account. Entirely outside Tamtry's control. |

Points worth stating plainly:

* **A multisig is not post-quantum protection.** A threshold of 2-of-3 means an attacker needs two keys instead of one, but each key is individually breakable by Shor once its public key is known. Thresholds protect against ordinary theft and loss, not against a break of the underlying curve.
* **Short authorization lifetimes do not help against a CRQC.** The 900-second maximum (see section 3) limits how long a *captured* signature can be replayed. An attacker who can compute the operator's private key can simply sign fresh messages.
* **Public key exposure.** A Solana address is the ed25519 public key, so it is always exposed. An EVM address is a hash of the public key, which stays hidden until the key signs something. Every EVM operator signature is passed in calldata, and an ECDSA public key can be recovered from a signature, so an operator key is exposed from its first use. Operator keys should therefore be treated as exposed.
* **Impact is bounded by design for the operator, not for wallets.** The operator can authorize launches but cannot withdraw vaults or move reserves (see [SPEC.md](../SPEC.md)). A broken operator key is a serious but contained failure. A broken wallet key is a theft from that wallet.

### 1.3 Harvest now, decrypt later

"Harvest now, decrypt later" means recording encrypted traffic today and decrypting it once a CRQC exists. It matters for **confidentiality**, so it applies to key agreement in TLS, not to signatures. A signature cannot be decrypted later. A signature scheme only needs to be secure at the time it is verified. For Tamtry this means:

* Most traffic between the web client, the launch server and the chains is public or protocol data. The sensitive links are the ones that carry credentials or signing requests, for example a link from the launch server to a remote signer or KMS, and any administrative access. Protect those with TLS that offers hybrid post-quantum key agreement, or keep them on a private network.
* Past on-chain signatures are public by nature. Their exposure is already counted in section 1.2.

## 2. What Tamtry cannot control

* **Chain-level signature schemes.** Transaction authentication on Solana (ed25519) and on the EVM chains (secp256k1) is defined by the chains. Tamtry cannot make a user's wallet post-quantum. The same applies to validator and consensus signatures.
* **Chain-level migration timing.** When post-quantum accounts or precompiles become available is decided by Ethereum and Solana governance and by other EVM chains' operators, not by this project.
* **Third-party wallets, Safe and hardware wallets.** Their signature support will follow the chains.
* **Browser and proxy TLS behavior.** Whether a given client negotiates a hybrid key exchange depends on the client and on whoever terminates TLS for the deployment.

## 3. Current mitigations in this repository

These reduce ordinary key-compromise risk and make later migration possible. They are **not** quantum defenses.

* **Hashes are quantum-adequate.** Solana authorization uses SHA-256 over a domain-separated, versioned message. EVM uses EIP-712 with keccak-256. See `crates/tamtry-message` and `evm/src/TamtryFactory.sol`.
* **EVM operator replacement without redeploying.** `TamtryFactory` provides `rotateOperator` (revokes the current key and proposes a new one on a 48-hour delay), `revokeOperator` (emergency stop), `proposeOperator` and `applyOperator`. The old key stops working immediately on rotation or revocation. The factory is not upgradeable, so this is the way to replace a compromised operator. Limitation: `_checkOperatorCandidate` rejects any candidate that has contract code, so the operator must be an externally owned account. Rotation can swap one secp256k1 key for another. It **cannot** install a post-quantum verifier.
* **Solana operator replacement.** The operator is set in `init`. The multisig can stop it at once with `revoke_operator`, or call `rotate_operator`, which revokes the current key and proposes a new ed25519 key on a 48-hour delay. Anyone completes the change with `apply_operator`. Like EVM, rotation swaps one classical key for another. It **cannot** install a post-quantum verifier.
* **Multisig control.** The fee multisig and the Ownable owner are intended to be Safes (or equivalent) with a threshold of at least 2-of-3 and hardware signers. The operator is a separate key and is not the multisig.
* **Short authorization lifetime.** Authorizations must expire within 900 seconds (`MAX_AUTH_TTL` on EVM, `MAX_AUTH_TTL_SECS` in the shared crate and the Solana program). The server currently issues 600-second authorizations. This bounds replay of captured signatures.
* **Replay protection.** Each authorization carries a nonce that can be used only once (`usedNonce` on EVM, an on-chain check on Solana). The launch server also keeps an append-only issued-nonce file and refuses to start without it.
* **Domain separation and versioning.** The signed hash carries a version prefix, the message binds a chain identifier, and each chain uses its own operator key. This makes it possible to introduce a new message format without ambiguity.

## 4. Recommended deployment practices

1. **Terminate TLS with hybrid post-quantum key agreement.** Use `X25519MLKEM768`, the hybrid of X25519 and ML-KEM-768 standardized for TLS 1.3 in [RFC 10024](https://www.rfc-editor.org/rfc/rfc10024.html). Options include a CDN or proxy that enables it by default (Cloudflare's [2025 status report](https://blog.cloudflare.com/pq-2025/) describes broad deployment) or OpenSSL 3.5 or newer, which [supports the group and includes it in its default list](https://docs.openssl.org/3.5/man3/SSL_CTX_set1_curves/). Check the real negotiated group on your own endpoint rather than assuming it. Keep a classical fallback for old clients.
2. **Protect the signer link.** If the launch server reaches a remote signer or KMS over a network, use hybrid PQ TLS or a private link, and authenticate both ends.
3. **Do not reuse operator keys.** Use a separate key per chain and per environment, as the spec already requires, and rotate on a schedule so that a key is not exposed for years. On EVM a fresh key's public key stays hidden until it first signs, but an operator key is exposed from its first launch authorization, so rotation shortens the exposure window and does not remove it.
4. **Keep large balances out of exposed-key accounts.** Where you control the account type, prefer accounts whose public key is not yet exposed, and avoid reusing addresses that have already signed.
5. **Keep the multisig set small and current.** Review owner keys regularly, and plan to replace them when your multisig implementation gains post-quantum signers.
6. **Monitor.** Watch operator and ownership events (`OperatorRevoked`, `OperatorProposed`, `OperatorProposalCanceled`, `OperatorApplied`, and ownership transfers) as described in [SPEC.md](../SPEC.md).
7. **Track chain announcements** (section 5) and decide on the migration triggers below before you need them.

## 5. Migration path

### 5.1 Where the chains are (checked 2026-12-07)

**Ethereum.**
* The Ethereum Foundation lists post-quantum readiness for execution, consensus and data as a goal. The site [pq.ethereum.org](https://pq.ethereum.org/) and the EF's [protocol priorities post](https://blog.ethereum.org/2026/09/07/protocol-priorities) describe a roadmap that includes a post-quantum key registry, post-quantum signature precompiles, and later full post-quantum consensus and transactions, with a stated target of late 2029. The roadmap is explicitly subject to change.
* [EIP-7932](https://eips.ethereum.org/EIPS/eip-7932) (Secondary Signature Algorithms) proposes a signature algorithm registry and a `sigrecover` precompile. [EIP-8483](https://eips.ethereum.org/EIPS/eip-8483) (Post-Quantum Material Registration) and [EIP-8530](https://eips.ethereum.org/EIPS/eip-8530) (Post-Quantum Consensus Signatures, replacing BLS with XMSS, draft) concern validators. These are proposals, not live features. Their status can change.
* Account abstraction ([ERC-4337](https://eips.ethereum.org/EIPS/eip-4337)) and contract signatures ([ERC-1271](https://eips.ethereum.org/EIPS/eip-1271)) already allow a smart account to define its own signature check, so a post-quantum verifier written in contract code is possible, though expensive. OpenZeppelin's `SignatureChecker`, which `TamtryFactory` uses, already falls back to ERC-1271 for contract signers. The factory simply forbids a contract operator today.

**Solana.**
* Solana core developers describe their plan in [Solana is going post-quantum](https://solana.com/news/solana-is-going-post-quantum): pre-registered recovery keys under NIST post-quantum schemes (target Q1 2027), a hash-based consensus upgrade (target end of 2027), and a proof-of-ownership approach (Ed25519-PoKoS) for seed-derived keys. These are targets, not shipped features.
* Anza's [analysis](https://www.anza.xyz/blog/securing-solana-against-a-powerful-quantum-adversary) discusses larger transactions, address versioning, and a proposed Falcon verification syscall, [SIMD-0461](https://github.com/solana-foundation/solana-improvement-documents/pull/461) (a pull request, at the time of writing). It states that none of this commits to a specific scheme.
* Third-party, opt-in tools exist, for example [Blueshift's Winternitz vault](https://github.com/blueshift-gg/solana-winternitz-vault) and its [research write-up](https://blueshift.gg/research/quantum-proofing-solana). They protect assets held inside such a vault. They do not protect ordinary accounts or fee payers. We have not reviewed their code, and this repository does not depend on them.

### 5.2 Why Tamtry does not implement a post-quantum operator signature today

* **Cost and standardization.** NIST has standardized ML-KEM ([FIPS 203](https://csrc.nist.gov/pubs/fips/203/final)), ML-DSA ([FIPS 204](https://csrc.nist.gov/pubs/fips/204/final)) and SLH-DSA ([FIPS 205](https://csrc.nist.gov/pubs/fips/205/final)). Signatures and public keys are much larger than ed25519 or ECDSA (the Solana team's table lists, for example, 2,420-byte ML-DSA-44 signatures and 7,856-byte SLH-DSA-128s signatures). Neither Ethereum nor Solana has a native, production verification primitive for them yet. A pure contract or program implementation would be costly, hard to audit and non-standard across chains. Shipping that in an unaudited launchpad would add risk without a clear benefit today.
* **Chain-level protection comes first.** Even a post-quantum operator would not protect user wallets, the multisig owners, or the chains themselves. The assets users hold are exposed to the chain's own signature scheme regardless of what Tamtry does.
* **Deployed contracts cannot be changed.** The EVM factory is not upgradeable, and both chains can only rotate to another key of the same classical scheme. A new signature scheme means a **new factory or program version**, not a configuration change.

### 5.3 Plan

1. **Now:** keep the classical scheme. Follow the practices in section 4. Make sure every deployment can be replaced (new factory or program version) with a clear announcement process.
2. **Triggers to start work:** a native post-quantum verification primitive is live and stable on a chain Tamtry supports (an Ethereum precompile, or a Solana syscall or precompile), or the chain's recovery-key or account-migration mechanism ships, or credible evidence moves the timeline of a CRQC earlier, or a regulator or auditor requires it.
3. **Design for the next version:**
   * Use a **hybrid** operator authorization: a launch is valid only if **both** the classical signature and a post-quantum signature verify. This keeps today's security if the new scheme has an implementation flaw, and keeps security if the classical scheme breaks.
   * On EVM, allow the operator to be a verifier contract (ERC-1271), which means relaxing the "no contract code" rule in a new factory. On Solana, add a post-quantum verification step in a new program version.
   * Add an explicit signature-scheme identifier to the domain-separated message so old and new formats cannot be confused.
   * Prefer standardized schemes (ML-DSA, SLH-DSA, or FN-DSA once final) over custom constructions. Treat stateful hash-based schemes (see [NIST SP 800-208](https://csrc.nist.gov/pubs/sp/800/208/final)) with care: reusing a one-time key breaks them.
   * Get an independent audit before mainnet use.
4. **Communicate:** because existing contracts cannot be edited, existing coins and pools continue to run on the old deployment. Operators and users need a published list of which deployment is current.

## 6. Crypto-agility checklist

Use this when reviewing a change or planning the migration.

- [ ] Every signature and hash use is listed with its algorithm, key owner and verification point (the table in section 1.2 is the starting point).
- [ ] Messages are domain-separated and versioned, and include a scheme identifier before a second scheme is introduced.
- [ ] Verification code is isolated in one place per chain, so a second scheme can be added without touching the pool logic.
- [ ] Test vectors for the authorization message (see `crates/tamtry-message`) are kept in step across every implementation that builds or checks it, and new schemes get vectors before any code ships.
- [ ] Operator keys are replaceable without a redeploy where the platform allows it (EVM: yes, for another EOA; Solana in this repository: no).
- [ ] Deployments are replaceable: there is a documented process for publishing a new factory or program version and retiring the old one.
- [ ] Operator and multisig keys have an owner, a rotation schedule and an emergency procedure, and exposed public keys are tracked.
- [ ] Authorization lifetimes stay short, and nonces are single-use and persisted.
- [ ] TLS endpoints are checked periodically for hybrid post-quantum key agreement, with a classical fallback.
- [ ] Links that carry secrets, such as signer and KMS channels, use hybrid post-quantum TLS or a private network.
- [ ] Gas, size and compute limits for post-quantum verification are re-measured when the chain adds or changes a primitive.
- [ ] Chain roadmaps listed in section 5.1 are re-read on a schedule, and this document is updated when they change.
- [ ] Any statement made to users says "post-quantum readiness plan", not "quantum-proof".

## 7. Sources

Standards and algorithms
* NIST FIPS 203, ML-KEM: <https://csrc.nist.gov/pubs/fips/203/final> (DOI [10.6028/NIST.FIPS.203](https://doi.org/10.6028/NIST.FIPS.203))
* NIST FIPS 204, ML-DSA: <https://csrc.nist.gov/pubs/fips/204/final> (DOI [10.6028/NIST.FIPS.204](https://doi.org/10.6028/NIST.FIPS.204))
* NIST FIPS 205, SLH-DSA: <https://csrc.nist.gov/pubs/fips/205/final> (DOI [10.6028/NIST.FIPS.205](https://doi.org/10.6028/NIST.FIPS.205))
* NIST IR 8547, Transition to Post-Quantum Cryptography Standards (final, October 2026): <https://csrc.nist.gov/pubs/ir/8547/final>
* NIST SP 800-208, stateful hash-based signatures: <https://csrc.nist.gov/pubs/sp/800/208/final>
* NIST post-quantum cryptography FAQ (Grover discussion): <https://csrc.nist.gov/projects/post-quantum-cryptography/faqs>
* Shor, polynomial-time algorithms for factoring and discrete logarithms: <https://arxiv.org/abs/quant-ph/9508027>
* Grover, a fast quantum mechanical algorithm for database search: <https://arxiv.org/abs/quant-ph/9605043>

TLS
* RFC 10024, hybrid key agreement for TLS 1.3 (X25519MLKEM768): <https://www.rfc-editor.org/rfc/rfc10024.html>
* OpenSSL 3.5 groups documentation: <https://docs.openssl.org/3.5/man3/SSL_CTX_set1_curves/>
* OpenSSL 3.5 release announcement: <https://openssl-library.org/post/2025-04-08-openssl-35-final-release/>
* Cloudflare, State of the post-quantum Internet in 2025: <https://blog.cloudflare.com/pq-2025/>

Ethereum
* Post-Quantum Ethereum: <https://pq.ethereum.org/>
* ethereum.org, post-quantum cryptography on Ethereum: <https://ethereum.org/roadmap/security/quantum-resistance/>
* EF Protocol, current and emerging priorities (2026-09-07): <https://blog.ethereum.org/2026/09/07/protocol-priorities>
* EIP-7932, Secondary Signature Algorithms: <https://eips.ethereum.org/EIPS/eip-7932>
* EIP-8483, Post-Quantum Material Registration: <https://eips.ethereum.org/EIPS/eip-8483>
* EIP-8530, Post-Quantum Consensus Signatures (draft): <https://eips.ethereum.org/EIPS/eip-8530>
* ERC-4337, account abstraction: <https://eips.ethereum.org/EIPS/eip-4337>
* ERC-1271, contract signature validation: <https://eips.ethereum.org/EIPS/eip-1271>

Solana
* Solana, "Solana is going post-quantum": <https://solana.com/news/solana-is-going-post-quantum>
* Anza, "Securing Solana Against a Powerful Quantum Adversary" (2026-04-27): <https://www.anza.xyz/blog/securing-solana-against-a-powerful-quantum-adversary>
* SIMD-0461, Falcon signature verification syscall (pull request): <https://github.com/solana-foundation/solana-improvement-documents/pull/461>
* Blueshift, Winternitz vault and write-up (third party): <https://github.com/blueshift-gg/solana-winternitz-vault>, <https://blueshift.gg/research/quantum-proofing-solana>
