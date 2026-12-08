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
| C1 | Critical (function) | Solana | Found by the end-to-end LiteSVM test added in the follow-up. `swap` cannot succeed: Tamtry is its own Token-2022 transfer-hook program, so a swap's coin transfer is Tamtry -> Token-2022 -> Tamtry, a re-entrant CPI the Solana runtime refuses (`ReentrancyNotAllowed`). Every buy and sell reverts. No funds can be stolen, but a creator's deposit would sit in a pool nobody can trade, with no liquidity exit. | **Not fixed. Blocks any Solana deployment.** Needs a design change, for example a separate hook program that owns the holder records. |
| H1 | High | EVM, Solana | `crankBuyback` / `crank_buyback` was permissionless and could spend the whole buyback balance in one call. A buy, crank, sell sandwich captured most of the buyback chest in one transaction (about 81% in a proof of concept). | **Fixed.** One crank spends at most 1% of the pair reserve (about a 2% price move, below the roughly 6% round-trip fee) and cranks are at least 600 seconds apart on each pool. Tests cover the cap, the interval, and sandwiches at several sizes, including a fuzz test. |
| H2 | High | Solana | `init` was permissionless. Anyone could call it between deploy and the deployer's `init` and install their own fee multisig and launch operator. | **Fixed.** `init` must be co-signed by the program's upgrade authority (checked through ProgramData). LiteSVM test added. |
| M1 | Medium | EVM | The operator check used `SignatureChecker`, which falls back to ERC-1271 if the operator address has code (for example an EIP-7702 delegation set after the operator was installed). | **Fixed.** `createCoin` accepts only an ECDSA signature recovered to the operator. Test added. |
| M2 | Medium | Server | Rate limits were keyed per IPv6 address (/128), so one client could rotate addresses, bypass the limits, and fill the fixed-size key map (denial of service for everyone else). | **Fixed.** IPv6 clients are keyed per /64, and expired keys are pruned before the map refuses new ones. Residual: an attacker with many /64 prefixes. |
| M3 | Medium | Server | Slow clients could hold a connection open indefinitely (slowloris): the read timeout reset on every byte. | **Fixed.** Each request has one overall read deadline. Tests added. |
| M4 | Medium | EVM, Solana | Any incoming transfer, even dust, reset the recipient's hold clock to the 1x reward weight. Third parties could grief long-term holders. | **Fixed.** A balance increase moves the hold start to the balance-weighted average of the old start and now (`held_after = ceil(old_balance * held_before / new_balance)`, never above `held_before`). Dust does not move a realistic balance's clock at all; aged dust topped up with a large buy stays near 1x. Foundry tests (including a fuzz test and a 50-transfer dust test), Solana unit tests, and a LiteSVM test on the real Token-2022 program. |
| M5 | Medium | Solana | The Solana launch operator could never be revoked or replaced, so a leaked operator key authorized launches forever. | **Fixed.** `revoke_operator` (immediate stop), `rotate_operator` (stop plus a 48-hour proposal) and `apply_operator` added; `create_coin` refuses launches while the operator is the zero key. LiteSVM test added. |
| M6 | Medium | Solana | `set_quote` accepted any Token-2022 quote mint. A transfer-fee, hook, or permanent-delegate mint could leave a pool short or let a third party move vault funds; a short vault locks the deposit behind `Insolvent`. | **Fixed.** Token-2022 quote mints may carry only metadata extensions, and `create_coin` checks that the vault holds exactly the deposit. Unit test added. |
| D1 | High (deps) | Web | `viem` / `ws` and a dev-only `cross-spawn` advisory. | **Fixed** by upgrading. |
| D2 | Medium (deps) | Server | `serde_json` advisories RUSTSEC-2026-0649 and RUSTSEC-2026-0650. | **Fixed** by upgrading to 1.0.157. |
| D3 | Moderate (deps) | Web | Six moderate npm advisories (`uuid`, `jayson`, `stream-json`) reached through `@solana/web3.js` 1.x and the Solflare adapter. | **Not fixed. Planned for a separate PR** (breaking upgrade of the Solana web stack). |
| D4 | Low (deps) | Server | `crypto-bigint` 0.5 timing advisory through `k256`. Signing is remote; only public verification runs locally. | **Not fixed.** Low impact here; track the upstream upgrade. |
| D5 | Info (deps) | Rust | `curve25519-dalek` AVX-512 backend advisory (backend not enabled); several unmaintained crates (for example `bincode`); the LiteSVM test crate uses an old `ed25519-dalek` for tests only. | **Not fixed.** Informational. |
| L1 | Low | Solana | Burning coins directly through Token-2022 skips the transfer hook, so holder accounting kept stale reward weight for the burned coins. No funds could be stolen. | **Fixed** (see "How direct burns are handled"). Unit tests and a LiteSVM burn-and-sync test. |
| L2 | Low | Server | The bearer token for the remote signer could travel over plain HTTP to any host if `signer_url` was a remote `http://` URL. | **Fixed.** Every signer URL (Solana and EVM, file or environment) must be `http://` to `127.0.0.1`, `[::1]`, or `localhost` with an explicit port, or startup fails. The resolved address is also checked to be loopback at connect time. `https://` is refused too, because the signer client has no TLS; a remote signer is reached through a local TLS tunnel. Tests added. |
| I1 | Info | Solana | A saturating subtraction in holder transfer accounting was reachable after a direct burn. | **Resolved by L1.** The hook now reconciles first and uses a checked subtraction. |
| I2 | Info | Solana, web | Solana `swap` has no explicit deadline (blockhash expiry applies). The web crank uses a minimum output of 1, now bounded by the 1% cap. | No change. |
| I3 | Info | All | Name squatting, no liquidity exit by design, and the USDC freeze authority are documented in `THREAT_MODEL.md` and `SPEC.md`. | No change. |

## Residual risk of the buyback limits

The 1% cap and 600-second interval make an atomic sandwich unprofitable, but cranks are still
public and predictable. A patient trader can position before an expected crank and sell after
it, and keepers compete for when cranks happen. The parameters are a trade-off between buyback
speed and extractable value and may need tuning.

## How direct burns are handled (L1)

Token-2022 lets an owner burn from their own account, and a burn does not run the transfer
hook. The holder record could then show more coins than the owner holds, and those phantom
coins kept earning a share of every fee.

The fix makes the record reconcilable and reconciles it on every path:

1. A holder record now mirrors exactly one token account, the owner's associated Token-2022
   account for the coin. Coins in any other token account earn no holder share. A same-owner
   move between the associated account and another account updates only the associated side.
2. `swap`, `claim_holder`, and every hook transfer first compare the record with the real
   account balance (the hook derives the pre-transfer balances from the post-transfer ones).
3. The new permissionless `sync_holder(owner)` instruction does the same for any holder at
   any time, so anyone (for example a crank keeper) can clear ghost weight without the
   owner's help. A closed account counts as zero.
4. When a record is reconciled downward, the burn time is unknown, so the burned coins earn
   nothing since the last checkpoint. Their share of the index is returned to the holder pot
   as unallocated quote and paid to the remaining holders with the next fee. The pot stays
   solvent, and burning cannot earn more than not burning.

The EVM coin has no holder-callable burn (only the buyback burns, from the coin contract
itself), so this case does not arise there.

New behavior to be aware of: wallets that keep coins in a non-associated token account do
not earn the holder share for those coins.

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

1. Fix C1 before any Solana deployment, and add an end-to-end swap test.
2. Independent audit of `evm/` and `programs/tamtry-solana/` before mainnet.
3. Do the D3 upgrade in its own PR.
4. Re-run dependency audits (`npm audit`, `cargo audit`) before each release.
