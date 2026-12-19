# Security Policy

> **UNAUDITED.** Tamtry has not had an independent security audit. Do not use it with real funds.

## Reporting a vulnerability

Please report vulnerabilities **privately** through GitHub Security Advisories: open the **Security** tab of this repository and choose **Report a vulnerability** (the "Security → Advisories → Report a vulnerability" flow).

- Do **not** open a public issue, pull request, or discussion for a vulnerability.
- Do **not** post proof-of-concept code, transaction hashes, or keys in public.
- Include the affected files or contracts, the chain, steps to reproduce, and the impact you expect.
- This is a personal open-source project with no bug bounty and no guaranteed response time. The maintainer will try to acknowledge reports within 7 days and agree on a disclosure date with you.

## Scope

In scope: the `evm/` contracts, `programs/tamtry-solana`, `crates/tamtry-message`, `server/` (the launch authorization server), and `web/`.

Out of scope: third-party dependencies (report those upstream), social engineering, and deployments run by other people.

## Deployment security checklist

Work through this list for every deployment. The step-by-step devnet commands are in [README.md](README.md#solana-devnet); the findings behind these items are in [docs/SECURITY_REVIEW.md](docs/SECURITY_REVIEW.md).

### Solana programs and the transfer hook

- [ ] **Same upgrade authority for both programs.** Solana deploys two programs: the main program `tamtry-solana` and the separate transfer-hook program `tamtry-hook`. Make the same hardware-backed multisig the upgrade authority of both. Eventually freeze both programs by removing the upgrade authority, once they are final.
  - Why the hook matters: every Tamtry coin names the hook program as its Token-2022 transfer hook, permanently (the hook authority is revoked when the coin is created). The hook cannot act outside a real Token-2022 transfer of a Tamtry coin, but whoever can upgrade it can deploy a hook that passes a false transfer amount to the main program during one. That skews the holder books that decide holder rewards, or can make every coin transfer fail. Treat a hook upgrade with the same care as a main-program upgrade.
- [ ] **Replace the placeholder hook program ID.** The hook ID in the repository is a placeholder, and nobody holds a key for it. Put your own hook program ID in both places, or the hook does not compile:
  - `programs/tamtry-hook/src/lib.rs`: `declare_id!(...)`
  - `programs/tamtry-solana/src/lib.rs`: `HOOK_PROGRAM_ID`
  - The main program ID is `declare_id!(...)` in `programs/tamtry-solana/src/lib.rs`.
- [ ] **Build each program on its own** with its own `--manifest-path` (a combined build unifies Cargo features and builds the main program without its entrypoint):

  ```bash
  cargo-build-sbf --manifest-path programs/tamtry-solana/Cargo.toml --no-default-features --features solana-<cluster>
  cargo-build-sbf --manifest-path programs/tamtry-hook/Cargo.toml  --no-default-features --features solana-<cluster>
  scripts/check-solana-artifact.sh target/deploy/tamtry_solana.so <cluster>
  ```

- [ ] **Deploy order: hook first, then main.** `create_coin` calls the hook program to write each coin's extra-account-metas list, so the hook must exist before the first launch. The hook program has no `init` and no configuration of its own.
- [ ] **Run `init` before making the main program immutable.** `init(operator)` must be co-signed by the program's upgrade authority. A program with no upgrade authority can never be initialized, so freezing it first locks it forever. Call `init` with the multisig as signer right after the deploy, then `set_quote` for each quote mint. `tamtry-solana-admin` (`solana-admin/`) builds these transactions. Pass `--dry-run` before `--send`. It refuses a mainnet RPC unless `--allow-mainnet` is set. See [README.md](README.md#solana-admin-cli).
- [ ] **Fresh deploy only.** Coins launched by an earlier build named the old program as their hook and cannot be migrated, because the hook authority is revoked. Deploy both programs fresh; do not upgrade an existing program in place. The config account now also stores `paused` and `pause_renounced`. An initialized config from an older build is the wrong size for this program.

### Configuration

- [ ] **Web hook program ID.** Set `NEXT_PUBLIC_TAMTRY_SOLANA_HOOK_PROGRAM_ID` in the web client to the deployed `tamtry-hook` program ID. The Solana part of the web client stays closed if it is missing or equal to the main program ID. The server does not need the hook ID.
- [ ] **After a Solana operator rotation**, update the server's `operator_pubkey` and the web client's `NEXT_PUBLIC_TAMTRY_OPERATOR_PUBKEY` together. A rotation takes effect 48 hours after `rotate_operator`, when anyone calls `apply_operator`; `revoke_operator` stops launches immediately.
- [ ] **Signer URLs are loopback `http://` only.** Every signer URL (Solana and EVM) must be `http://` to `127.0.0.1`, `[::1]`, or `localhost` with an explicit port, or the server refuses to start. Reach a remote signer only through a local TLS tunnel that ends on loopback.

### Composability and compute

- [ ] **CPI depth.** A wallet transfer of a coin is one CPI level deeper than before (Token-2022 -> `tamtry-hook` -> `tamtry-solana`). Solana limits CPI depth, so programs that move a Tamtry coin through their own CPI have one level less room; test any such integration.
- [ ] **Compute.** A wallet transfer costs about 90,000 compute units in the LiteSVM test, within the default 200,000 per instruction. Instructions that combine a coin transfer with other work should set a compute-unit limit above that.

### Before mainnet

- [ ] **Independent professional audit.** This repository's review is internal, not a professional audit. Get an independent audit of `evm/`, `programs/tamtry-solana/` and `programs/tamtry-hook/`, including the transfer-hook boundary, before any mainnet deployment.

## Pre-testnet hardening

These items were checked in the repository. They are not a deployment and they are not an audit.

- [x] **Automated tests.** `forge test` covers the EVM contracts. `cargo test` covers `tamtry-message`, both Solana programs (localnet), `tamtry-launch-auth`, `tamtry-signer`, and `tamtry-solana-admin`. The web job lints, typechecks, tests, and builds.
- [x] **Dependency and static-analysis CI.** `.github/workflows/security.yml` runs `cargo audit`, `npm audit` (high severity fails the job; the known moderate Solana advisories are an allowlist), and Slither. `scripts/check-slither.py` fails on a new high or medium finding in `evm/src`. The six findings it allows are reviewed false positives (WETH deposit, zero-dust equality, a reverting `receive`, and a checked `tryRecoverCalldata`).
- [x] **Loopback operator signer.** `signer/` implements the HTTP contract in `THREAT_MODEL.md` for one chain and one key. It binds to `127.0.0.1` or `::1` only, requires a bearer, loads the key from a file or the environment, and keeps a separate append-only nonce file. The server binary still holds no operator key.
- [x] **Repository unaudited warning.** `README.md` and this file state that Tamtry has not had an independent security audit and must not be used with real funds. The web client keeps CSP, upload checks, and wallet signature checks; it does not show a persistent experimental banner.
- [x] **Emergency controls present in the contracts.** `revokeOperator` / `revoke_operator` stops new launches immediately and does not stop buys or sells on live pools. `pause` / `unpause` is the full stop: while it is set, `createCoin` / `create_coin` and `swap` (buy and sell) revert `Paused`. On EVM the Ownable owner calls it (that owner starts as the fee multisig and moves only through `transferOwnership` / `acceptOwnership`). On Solana the fee multisig calls `pause`, `unpause`, and `renounce_pause` on the config account. Peer transfers, claims, protocol withdrawals, and the buyback crank stay open, so a pause freezes trading and does not freeze the coin or trap accrued fees. The hook program has no pause flag: buys and sells are only `swap` on the main program. `renouncePause` / `renounce_pause` permanently disables the switch and reverts while the protocol is paused, so trading cannot be frozen with no one left to resume it. `rotateOperator` still stops the current operator key in the same transaction and starts a 48-hour replacement. `setQuote(asset, minDeposit, false)` removes a quote from new launches and does not touch existing pools. Calling any of these on a live deployment is an operator action and is not done by this repository.
- [x] **Guarded-beta ceilings.** The server config accepts optional `limits.max_authorizations`. The signer accepts optional `max_signatures`. Per-IP and per-wallet rate limits were already enforced. Leaving the new ceilings unset does not change existing behavior.

### Still required before mainnet

Leave these unticked until a person does them. This pull request does not.

- [ ] **Independent professional audit** of `evm/`, `programs/tamtry-solana/`, and `programs/tamtry-hook/`, including the transfer-hook boundary and the pause authority.
- [ ] **Renounce the pause switch after that audit**, if the deployment should no longer be able to freeze trading. Call `renouncePause` (EVM owner) or `renounce_pause` (Solana fee multisig) only while the protocol is unpaused. The call is irreversible. Operator rotation stays with the owner or multisig; `renounceOwnership` on the factory still reverts.
- [ ] **Hardware wallet or HSM** for each operator key. `signer/` is a software process for a testnet VPS, not a hardware signer.
- [ ] **Safe (or equivalent) multisig**, at least 2-of-3, with hardware signers, for the factory owner, the fee multisig, and both Solana upgrade authorities.
- [ ] **Mainnet deploy** of the reviewed bytecode, on one chain, only after the audit and the multisig are in place. This repository does not deploy.

### Dependency notes that are still open

- **`@solana/web3.js` 1.99.0 (npm, moderate).** 1.99.0 is the last 1.x release. `npm audit` reports six moderate advisories (`GHSA-528h-pc64-c93x`, `GHSA-hqr4-qq8f-hg3x`, `GHSA-mjw6-4jj6-33hc` through `jayson` → `stream-json`, and `GHSA-w5hq-g745-h8pq` through `uuid` in `@solflare-wallet/sdk` and `jayson`). The only audit fix is `@solana/web3.js` 3.x, which removes `PublicKey`, `Transaction`, and `VersionedTransaction`. The web client and the Phantom, Solflare, and Backpack adapters are built on that 1.x API, so the upgrade is not a version bump. The `uuid` bug is a missing bounds check when the caller passes a buffer; this app calls `v4()` with no buffer. The `stream-json` bugs are a browser-tab denial of service and a prototype-pollution issue in the Solana JSON-RPC parser, which a malicious RPC can hit. Use a trusted RPC. Do not treat a green `npm audit` as a clean tree until the Solana client is migrated.
- **`curve25519-dalek` 4.1.3 (RUSTSEC-2026-0620).** The bad backend is AVX-512. On 4.1.3 that backend is compiled only with nightly, and only if the CPU has `avx512ifma` and `avx512vl`. Anchor and the Solana crates pin 4.1.3, so a low-risk bump is not available. CI uses stable Rust 1.100.0. Do not build this repo with nightly or `-C target-cpu=native`.
- **`crypto-bigint` (RUSTSEC-2026-0387) is fixed in this tree.** `k256` is 0.14.0, which uses `crypto-bigint` 0.7.12. The server and the signer both build against that version. `cargo audit` no longer reports this id.
- **`bincode` 1.3.3** is unmaintained (RUSTSEC-2025-0141) and is pulled in by the Solana crates. There is no fixed upgrade. It is not the authorization encoding.

## Never commit secrets

Never put private keys, seed phrases, API keys, or `.env` files in issues, pull requests, or commits. If you find a secret in this repository, report it privately as described above.

## Post-quantum considerations

The operator signatures that authorize launches (ed25519 on Solana, secp256k1 on EVM) and all wallet and multisig keys rely on elliptic-curve cryptography, which a sufficiently large quantum computer would break. The project does not claim to be quantum-proof. See [docs/POST_QUANTUM.md](docs/POST_QUANTUM.md) for the threat model, current mitigations, deployment recommendations and the migration plan.
