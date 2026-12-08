# Internal security review, December 2026

> **This is an internal code review, not a professional security audit.** It was done by the
> maintainer with automated assistance on 2026-12-08. It does not certify that Tamtry is free of
> vulnerabilities, and it does not replace an independent audit. **Get an independent audit of
> the EVM contracts and the Solana program before any mainnet deployment.**

## Scope

* `evm/` (factory, coin, math, Foundry tests)
* `programs/tamtry-solana/` and `tests/create-coin/` (Anchor program, LiteSVM tests)
* `server/` and `crates/` (HTTP API, challenge flow, remote signers, rate limits)
* `web/` (Next.js client, CSP headers, transaction builders)
* `.github/workflows/` and dependency lockfiles
* A secret and personal-data scan of the whole tree and the commit metadata

Out of scope: deployed infrastructure, the remote signer implementations, wallets, RPC
providers, and economic modelling beyond the specific attacks below.

## Findings

Severity is the reviewer's judgement for a mainnet deployment.

| ID | Severity | Area | Finding | Status |
|---|---|---|---|---|
| H1 | High | EVM, Solana | `crankBuyback` / `crank_buyback` was permissionless and could spend the whole buyback balance in one call. A buy, crank, sell sandwich captured most of the buyback chest in one transaction (about 81% in a proof of concept). | **Fixed.** One crank spends at most 1% of the pair reserve (about a 2% price move, below the roughly 6% round-trip fee) and cranks are at least 600 seconds apart on each pool. Tests cover the cap, the interval, and sandwiches at several sizes, including a fuzz test. |
| H2 | High | Solana | `init` was permissionless. Anyone could call it between deploy and the deployer's `init` and install their own fee multisig and launch operator. | **Fixed.** `init` must be co-signed by the program's upgrade authority (checked through ProgramData). LiteSVM test added. |
| M1 | Medium | EVM | The operator check used `SignatureChecker`, which falls back to ERC-1271 if the operator address has code (for example an EIP-7702 delegation set after the operator was installed). | **Fixed.** `createCoin` accepts only an ECDSA signature recovered to the operator. Test added. |
| M2 | Medium | Server | Rate limits were keyed per IPv6 address (/128), so one client could rotate addresses, bypass the limits, and fill the fixed-size key map (denial of service for everyone else). | **Fixed.** IPv6 clients are keyed per /64, and expired keys are pruned before the map refuses new ones. Residual: an attacker with many /64 prefixes. |
| M3 | Medium | Server | Slow clients could hold a connection open indefinitely (slowloris): the read timeout reset on every byte. | **Fixed.** Each request has one overall read deadline. Tests added. |
| M4 | Medium | EVM, Solana | Any incoming transfer, even dust, resets the recipient's hold clock to the 1x reward weight. Third parties can grief long-term holders. This matches the current spec. | **Not fixed. Needs a product decision** (for example a balance-weighted average of the hold start). |
| M5 | Medium | Solana | The Solana launch operator could never be revoked or replaced, so a leaked operator key authorized launches forever. | **Fixed.** `revoke_operator` (immediate stop), `rotate_operator` (stop plus a 48-hour proposal) and `apply_operator` added; `create_coin` refuses launches while the operator is the zero key. LiteSVM test added. |
| M6 | Medium | Solana | `set_quote` accepted any Token-2022 quote mint. A transfer-fee, hook, or permanent-delegate mint could leave a pool short or let a third party move vault funds; a short vault locks the deposit behind `Insolvent`. | **Fixed.** Token-2022 quote mints may carry only metadata extensions, and `create_coin` checks that the vault holds exactly the deposit. Unit test added. |
| D1 | High (deps) | Web | `viem` / `ws` and a dev-only `cross-spawn` advisory. | **Fixed** by upgrading. |
| D2 | Medium (deps) | Server | `serde_json` advisories RUSTSEC-2026-0649 and RUSTSEC-2026-0650. | **Fixed** by upgrading to 1.0.157. |
| D3 | Moderate (deps) | Web | Six moderate npm advisories (`uuid`, `jayson`, `stream-json`) reached through `@solana/web3.js` 1.x and the Solflare adapter. | **Not fixed.** Needs a breaking upgrade of the Solana web stack. |
| D4 | Low (deps) | Server | `crypto-bigint` 0.5 timing advisory through `k256`. Signing is remote; only public verification runs locally. | **Not fixed.** Low impact here; track the upstream upgrade. |
| D5 | Info (deps) | Rust | `curve25519-dalek` AVX-512 backend advisory (backend not enabled); several unmaintained crates (for example `bincode`); the LiteSVM test crate uses an old `ed25519-dalek` for tests only. | **Not fixed.** Informational. |
| L1 | Low | Solana | Burning coins directly through Token-2022 skips holder accounting, leaving stale reward weight. No funds can be stolen. | **Not fixed.** Needs a design choice. |
| L2 | Low | Server | The bearer token for the remote signer travels over plain HTTP if `signer_url` is `http://`. The threat model already requires a private network. | **Documented, not enforced.** Decision: restrict `signer_url` to loopback or HTTPS. |
| I1 | Info | Solana | A saturating subtraction in holder transfer accounting appears unreachable. | No change. |
| I2 | Info | Solana, web | Solana `swap` has no explicit deadline (blockhash expiry applies). The web crank uses a minimum output of 1, now bounded by the 1% cap. | No change. |
| I3 | Info | All | Name squatting, no liquidity exit by design, and the USDC freeze authority are documented in `THREAT_MODEL.md` and `SPEC.md`. | No change. |

## Residual risk of the buyback limits

The 1% cap and 600-second interval make an atomic sandwich unprofitable, but cranks are still
public and predictable. A patient trader can position before an expected crank and sell after
it, and keepers compete for when cranks happen. The parameters are a trade-off between buyback
speed and extractable value and may need tuning.

## Areas checked without findings

* EIP-712 domain and replay binding; ed25519 authorization binding on Solana
* Server challenge-to-launch field binding, CORS allowlist, and logs (no secrets logged)
* CI: actions pinned by commit SHA, read-only token permissions, hash-checked downloads
* Web: no unsafe HTML sinks found, strict Content Security Policy, mint keypair generated client-side

No finding in this list means "not found by this review", not "absent".

## Secret and personal-data scan

The full tree and commit metadata were scanned for private keys, API tokens, passwords, personal
email addresses, local file-system paths, and key directories. Nothing was found. Example
addresses use the reserved `example.invalid` domain, and commits use a GitHub no-reply address.

## Recommendations

1. Independent audit of `evm/` and `programs/tamtry-solana/` before mainnet.
2. Decide M4, L1, L2 and D3.
3. Re-run dependency audits (`npm audit`, `cargo audit`) before each release.
