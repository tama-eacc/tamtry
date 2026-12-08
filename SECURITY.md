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
- [ ] **Run `init` before making the main program immutable.** `init(operator)` must be co-signed by the program's upgrade authority. A program with no upgrade authority can never be initialized, so freezing it first locks it forever. Call `init` with the multisig as signer right after the deploy, then `set_quote` for each quote mint.
- [ ] **Fresh deploy only.** Coins launched by an earlier build named the old program as their hook and cannot be migrated, because the hook authority is revoked. Deploy both programs fresh; do not upgrade an existing program in place.

### Configuration

- [ ] **Web hook program ID.** Set `NEXT_PUBLIC_TAMTRY_SOLANA_HOOK_PROGRAM_ID` in the web client to the deployed `tamtry-hook` program ID. The Solana part of the web client stays closed if it is missing or equal to the main program ID. The server does not need the hook ID.
- [ ] **After a Solana operator rotation**, update the server's `operator_pubkey` and the web client's `NEXT_PUBLIC_TAMTRY_OPERATOR_PUBKEY` together. A rotation takes effect 48 hours after `rotate_operator`, when anyone calls `apply_operator`; `revoke_operator` stops launches immediately.
- [ ] **Signer URLs are loopback `http://` only.** Every signer URL (Solana and EVM) must be `http://` to `127.0.0.1`, `[::1]`, or `localhost` with an explicit port, or the server refuses to start. Reach a remote signer only through a local TLS tunnel that ends on loopback.

### Composability and compute

- [ ] **CPI depth.** A wallet transfer of a coin is one CPI level deeper than before (Token-2022 -> `tamtry-hook` -> `tamtry-solana`). Solana limits CPI depth, so programs that move a Tamtry coin through their own CPI have one level less room; test any such integration.
- [ ] **Compute.** A wallet transfer costs about 90,000 compute units in the LiteSVM test, within the default 200,000 per instruction. Instructions that combine a coin transfer with other work should set a compute-unit limit above that.

### Before mainnet

- [ ] **Independent professional audit.** This repository's review is internal, not a professional audit. Get an independent audit of `evm/`, `programs/tamtry-solana/` and `programs/tamtry-hook/`, including the transfer-hook boundary, before any mainnet deployment.

## Never commit secrets

Never put private keys, seed phrases, API keys, or `.env` files in issues, pull requests, or commits. If you find a secret in this repository, report it privately as described above.

## Post-quantum considerations

The operator signatures that authorize launches (ed25519 on Solana, secp256k1 on EVM) and all wallet and multisig keys rely on elliptic-curve cryptography, which a sufficiently large quantum computer would break. The project does not claim to be quantum-proof. See [docs/POST_QUANTUM.md](docs/POST_QUANTUM.md) for the threat model, current mitigations, deployment recommendations and the migration plan.
