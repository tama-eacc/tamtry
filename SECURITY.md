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

## Never commit secrets

Never put private keys, seed phrases, API keys, or `.env` files in issues, pull requests, or commits. If you find a secret in this repository, report it privately as described above.

## Post-quantum considerations

The operator signatures that authorize launches (ed25519 on Solana, secp256k1 on EVM) and all wallet and multisig keys rely on elliptic-curve cryptography, which a sufficiently large quantum computer would break. The project does not claim to be quantum-proof. See [docs/POST_QUANTUM.md](docs/POST_QUANTUM.md) for the threat model, current mitigations, deployment recommendations and the migration plan.
