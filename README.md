<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/logo-dark.svg">
    <img src="docs/assets/logo-light.svg" alt="Tamtry" width="280">
  </picture>
</p>

# Tamtry Launchpad

> ## WARNING: UNAUDITED. DO NOT USE WITH REAL FUNDS.
>
> This code has **not** been audited by an independent security firm. It is provided **as is, without any warranty of any kind** (see [LICENSE](LICENSE)). Do not deploy it to a mainnet or use it with real money unless an independent audit has reviewed your exact deployment. Everything in this guide is meant for local development and **testnets**. You are fully responsible for anything you deploy.

Tamtry is an open-source coin launchpad. A creator launches **one coin on one chain**, paired with one asset from that chain's allowlist. Trading uses a constant-product pool inside the coin contract or program (no external DEX). A fixed 3% trade fee is split between the launchpad, the coin creator, the holders, and a buyback-and-burn.

Read [SPEC.md](SPEC.md) for the exact rules and [THREAT_MODEL.md](THREAT_MODEL.md) for the launch-authorization threat model. Report vulnerabilities privately, see [SECURITY.md](SECURITY.md).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/grok-logomark-light.svg">
  <img src="docs/assets/grok-logomark-dark.svg" alt="Grok" height="16" align="top">
</picture> Built with Grok.

## Contents

1. [Architecture](#architecture)
2. [Supported chains and quote allowlist](#supported-chains-and-quote-allowlist)
3. [Prerequisites](#prerequisites)
4. [Install](#install)
5. [Configuration](#configuration)
6. [Build and test each component](#build-and-test-each-component)
7. [Run locally](#run-locally)
8. [Deploy to testnets](#deploy-to-testnets)
9. [Solana admin CLI](#solana-admin-cli)
10. [Add quote tokens through the fee multisig](#add-quote-tokens-through-the-fee-multisig)
11. [Emergency pause](#emergency-pause)
12. [Security notes](#security-notes)
13. [License](#license)

## Architecture

| Path | What it is |
|-|-|
| `programs/tamtry-solana` | Solana program (Anchor, Token-2022): `create_coin`, `swap`, claims, buyback crank, the holder books, and the emergency pause. |
| `programs/tamtry-hook` | The coins' Token-2022 transfer-hook program. It holds only each mint's extra-account-metas list and forwards plain transfers to `tamtry-solana::hook_transfer`, signed by its `hook-authority` PDA. |
| `evm/` | Solidity (Foundry). `TamtryFactory` creates `TamtryCoin` pools with CREATE2. One factory per EVM chain, non-upgradeable. |
| `crates/tamtry-message` | Canonical launch-authorization encodings shared by the server and the program: SHA-256 plus ed25519 for Solana, EIP-712 plus secp256k1 for EVM. Includes test vectors. |
| `server/` | Launch authorization server (`tamtry-launch-auth`). It validates a launch request and asks a **remote signer** for the operator signature. It never holds an operator key. |
| `signer/` | Optional loopback HTTP signer (`tamtry-signer`) for one operator key. The server does not link it. See [signer/README.md](signer/README.md). |
| `web/` | Next.js static web client (wallet connect, launch form, swap, docs page). |
| `tests/create-coin` | LiteSVM integration tests on the real Token-2022 program: `create_coin`, buys and sells through the hook, wallet transfers, burns and `sync_holder`, claims, the buyback crank, operator rotation, the emergency pause, the admin CLI instructions, and refused direct or spoofed hook calls. |
| `solana-admin/` | `tamtry-solana-admin`, the Solana admin CLI: `init`, `set-quote`, pause controls, and operator rotation. It does not deploy the program. |
| `scripts/` | `check-solana-artifact.sh` verifies that a built `.so` contains exactly one cluster id. |

How a launch works:

1. The creator fills in the launch form in the web client and signs a login challenge with their wallet.
2. The web client calls the launch server (`POST /v1/challenge`, `POST /v1/launch`). The server checks the name, ticker, URI, pair allowlist, rate limits, and the 60-minute same-coin gap, writes a fresh nonce to an append-only file, then asks the remote signer.
3. The server returns the operator signature. The web client rebuilds the digest itself and verifies the signature before asking the wallet to send anything.
4. The creator's wallet sends one transaction on the chosen chain. The factory or program verifies the operator signature, the expiry, the nonce, and the chain, then creates the coin and the pool.
5. The web client reports the result with `POST /v1/launch/confirm`.

## Supported chains and quote allowlist

| Chain | Id / cluster | Notes |
|-|-|-|
| Solana | `mainnet`, `devnet`, `localnet` (one cluster per program build) | Mint address ends in `tagc`. |
| Robinhood Chain | 4663 | Coin address ends in `7a6c`. |
| BNB Smart Chain | 56 (testnet 97) | Coin address ends in `7a6c`. |
| Base | 8453 (Sepolia 84532) | Coin address ends in `7a6c`. |

Each chain has its own factory (or program), its own operator key, and its own fee multisig. An authorization is bound to one chain and cannot be replayed on another. Nothing in this repository is deployed for you.

The quote (pair) allowlist is **not compiled into the contracts**. On EVM chains the fee multisig manages it on-chain with `setQuote`. On Solana it is managed with `set_quote`. The addresses below are the intended go-live lists, given as documentation. Always verify addresses yourself before using them.

| Chain | Pair assets |
|-|-|
| Solana | WSOL, USDC, and already-circulating stock-token mints (matched by mint address, never by symbol). |
| Robinhood Chain (4663) | WETH and existing Stock Tokens (addresses filled in by the multisig). |
| BNB Smart Chain (56) | WBNB `0xbb4CdB9CBd36B01bD1cBaEBF2De08d9173bc095c` (18 decimals), BSC-USD `0x55d398326f99059fF775485246999027B3197955` (18 decimals, Binance-Peg, **not** official Tether), USDC `0x8AC76a51cc950d9822D68b83fE1Ad97B32Cd580d` (18 decimals, Binance-Peg, **not** Circle native). |
| Base (8453) | WETH9 `0x4200000000000000000000000000000000000006` (18 decimals), Circle native USDC `0x833589fCD6eDb6E08f4c7C32D4f71b54bdA02913` (**6 decimals**). Do **not** whitelist USDbC. |
| BSC testnet (97) | WBNB `0xae13d989daC2f0dEbFf460aC112a837C89BAa7cd` (18 decimals). |
| Base Sepolia (84532) | WETH9 `0x4200000000000000000000000000000000000006`, Circle test USDC `0x036CbD53842c5426634e7929541eC2318f3dCF7e` (6 decimals). |

Amounts (`minDeposit`, `pairDeposit`) are always **raw token base units**. Ten Circle USDC is `10000000`, not `10 ether`.

## Prerequisites

| Tool | Version used by CI | Needed for |
|-|-|-|
| Git | any recent | clone with submodules |
| Rust | 1.100.0 (`rustup toolchain install 1.100.0`) | `tamtry-message`, the Solana program, the server |
| Node.js and npm | Node 22.x, npm 10.9.9 | `web/` |
| Foundry | v1.9.0 (`foundryup`) | `evm/` (solc 0.8.31 is downloaded by Foundry) |
| Agave / Solana CLI | 4.3.2 (provides `cargo-build-sbf`, `solana`) | building and deploying the Solana program, LiteSVM tests |
| Python 3 | any recent | `scripts/check-solana-artifact.sh` |
| A hardware wallet or keystore | | signing testnet deploy transactions |

The EVM contracts depend on two git submodules (OpenZeppelin Contracts v5.7.0 and forge-std v1.17.0), both pinned to public upstream commits.

## Install

```bash
git clone --recurse-submodules https://github.com/<your-account>/tamtry.git
cd tamtry
# If you cloned without --recurse-submodules:
git submodule update --init --recursive

# Web dependencies. Scripts are disabled on purpose.
cd web && npm ci --ignore-scripts && cd ..

# Rust and Foundry dependencies are fetched on first build.
```

## Configuration

Nothing secret belongs in this repository or in any `NEXT_PUBLIC_*` variable. Public values go in environment variables for the web build. Secrets (bearer tokens for the signer) go in the environment of the server process only. Operator **private keys never touch the server or the web client**: they live in a hardware wallet, KMS/HSM, or an external signer service.

### Web client: environment variables

Copy `web/.env.example` to `web/.env.local` and fill in only what you need. Every variable is public (it ends up in the browser bundle). Empty values keep that chain in a "coming soon" state and the wallet is never asked to sign.

| Variable | Meaning |
|-|-|
| `NEXT_PUBLIC_TAMTRY_DEMO` | `1` shows labeled DEMO rows. Leave unset otherwise. |
| `NEXT_PUBLIC_TAMTRY_AUTH_URL` | Launch authorization server URL. HTTPS, or `http://127.0.0.1:<port>` for a local proxy. |
| `NEXT_PUBLIC_TAMTRY_AUTH_DOMAIN`, `NEXT_PUBLIC_TAMTRY_AUTH_URI` | Domain and URI used in the wallet login message. Must match the server config `domain` and `uri`. |
| `NEXT_PUBLIC_TAMTRY_OPERATOR_PUBKEY` | 32-byte ed25519 Solana operator public key (hex). |
| `NEXT_PUBLIC_TAMTRY_SOLANA_RPC_URL`, `NEXT_PUBLIC_TAMTRY_SOLANA_PROGRAM_ID` | Solana RPC and the deployed program id. |
| `NEXT_PUBLIC_TAMTRY_SOLANA_HOOK_PROGRAM_ID` | The deployed `tamtry-hook` program id. It must equal `HOOK_PROGRAM_ID` compiled into `tamtry-solana` and differ from the program id. Empty keeps Solana launches and swaps closed. |
| `NEXT_PUBLIC_SOLANA_CLUSTER` | `mainnet`, `devnet`, or `localnet`. Must match the program build and the server. |
| `NEXT_PUBLIC_TAMTRY_SOLANA_QUOTES` | JSON array of `{symbol,address,decimals,tokenProgram,wrapNative}`. |
| `NEXT_PUBLIC_SOLANA_ADDRESS_LOOKUP_TABLE` | Address lookup table for `create_coin` (see `web/scripts/address-lookup-table.md`). Empty keeps signing closed. |
| `NEXT_PUBLIC_TAMTRY_<CHAIN>_RPC_URL` | RPC for the chain. `<CHAIN>` is `BSC`, `BASE`, `BSC_TESTNET`, or `BASE_SEPOLIA`. Robinhood uses `NEXT_PUBLIC_TAMTRY_ROBINHOOD_RPC_URL`. |
| `NEXT_PUBLIC_TAMTRY_<CHAIN>_FACTORY_ADDRESS` | Deployed factory address on that chain. |
| `NEXT_PUBLIC_TAMTRY_<CHAIN>_FEE_MULTISIG` | The fee multisig address for that chain. |
| `NEXT_PUBLIC_TAMTRY_<CHAIN>_OPERATOR` | 20-byte operator address for that chain. |
| `NEXT_PUBLIC_TAMTRY_<CHAIN>_QUOTES` | JSON array of `{symbol,address,decimals,wrapNative}` for that chain. |
| `NEXT_PUBLIC_TAMTRY_INDEXER_URL` | Optional indexer. |
| `NEXT_PUBLIC_TAMTRY_IMAGE_HOSTS` | Comma-separated https hosts allowed for coin images. |

Rules enforced by the web client: RPC and auth URLs must not contain API keys (use a keyless endpoint or a same-origin proxy), and a production build rejects `localhost` and `127.0.0.1`. A testnet stays hidden until one of its variables is set, and signing stays off until that chain's factory, chain id, operator, and quotes are all set. The Content-Security-Policy `connect-src` is generated into `web/out/_headers` at build time, so **rebuild after changing any variable**.

Example for BSC testnet (all values are placeholders):

```bash
NEXT_PUBLIC_TAMTRY_AUTH_URL=http://127.0.0.1:8080
NEXT_PUBLIC_TAMTRY_AUTH_DOMAIN=localhost
NEXT_PUBLIC_TAMTRY_AUTH_URI=http://localhost:3000
NEXT_PUBLIC_TAMTRY_BSC_TESTNET_RPC_URL=<a keyless BSC testnet RPC URL>
NEXT_PUBLIC_TAMTRY_BSC_TESTNET_FACTORY_ADDRESS=<your testnet factory>
NEXT_PUBLIC_TAMTRY_BSC_TESTNET_FEE_MULTISIG=<your testnet fee multisig>
NEXT_PUBLIC_TAMTRY_BSC_TESTNET_OPERATOR=<your testnet operator address>
NEXT_PUBLIC_TAMTRY_BSC_TESTNET_QUOTES='[{"symbol":"WBNB","address":"0xae13d989daC2f0dEbFf460aC112a837C89BAa7cd","decimals":18,"wrapNative":true}]'
```

### Launch server: config file and environment

Copy `server/config.example.json` to a file **outside the repository** (for example `/etc/tamtry/config.json`, or any path that is not tracked) and replace every `REPLACE_WITH_...` placeholder. The file never contains secrets. Unknown fields are rejected.

| Key | Meaning |
|-|-|
| `bind` | Address to listen on, for example `127.0.0.1:8080`. Plain HTTP. Put a TLS reverse proxy in front and do not expose this port. |
| `store_path` | JSON file for launch reservations, for example `data/launches.json`. |
| `issued_nonce_path` | **Pre-created** empty append-only file for authorization nonces, for example `data/issued-nonces.bin`. Must be writable and must differ from `store_path`. Create it with `mkdir -p data && : > data/issued-nonces.bin`. Back it up and never delete it while signing is on. |
| `signer_url`, `operator_pubkey` | Remote ed25519 signer URL for Solana and its public key (hex). The URL must be `http://` to `127.0.0.1`, `[::1]`, or `localhost` with an explicit port, or the server refuses to start. Reach a signer on another machine through a local TLS tunnel (see `THREAT_MODEL.md`). |
| `domain`, `uri`, `allowed_origins` | Login domain, URI, and CORS allowlist (no `*`). |
| `trusted_proxy` | One reverse-proxy IP whose forwarded client address is trusted, or `null`. |
| `solana` | `{ "cluster", "program", "quotes" }` for the Solana program. |
| `evm` | Object keyed by decimal chain id (`4663`, `56`, `97`, `8453`, `84532`). Each entry: `name`, `program` (factory address), `quotes` (addresses, or `{address,decimals,symbol}` objects), `operator`, optional `signer_url` (same loopback-only rule as the Solana `signer_url`). |
| `limits` | Rate limits, body size, and timeouts. Optional `max_authorizations` (positive integer or `null`) caps how many authorization nonces this process will issue. |

One process must not mix mainnet ids (`56`, `8453`, `4663`) with testnet ids (`97`, `84532`), and two chains must not share an operator. Use **a separate config file for testnets**. The server refuses to start on a partial or inconsistent configuration.

Secrets and overrides come from the environment only:

| Variable | Meaning |
|-|-|
| `TAMTRY_SIGNER_BEARER` | Bearer token sent to the Solana remote signer. **Required.** |
| `TAMTRY_SIGNER_URL`, `TAMTRY_OPERATOR_PUBKEY`, `TAMTRY_BIND`, `TAMTRY_STORE_PATH` | Optional overrides of the matching config keys. |
| `TAMTRY_ISSUED_NONCE_PATH` | Overrides `issued_nonce_path`. |
| `TAMTRY_WATCHER_TOKEN` | Optional token for the confirm watcher endpoint. |
| `TAMTRY_BSC_TESTNET_OPERATOR`, `TAMTRY_BSC_TESTNET_SIGNER_URL`, `TAMTRY_BSC_TESTNET_SIGNER_BEARER` | Operator address, remote signer URL, and bearer for BSC testnet (97). |
| `TAMTRY_BASE_SEPOLIA_OPERATOR`, `TAMTRY_BASE_SEPOLIA_SIGNER_URL`, `TAMTRY_BASE_SEPOLIA_SIGNER_BEARER` | The same three for Base Sepolia (84532). |
| `TAMTRY_BSC_*`, `TAMTRY_BASE_*`, `TAMTRY_ROBINHOOD_*` | The same three for BSC (56), Base (8453), and Robinhood (4663). |
| `TAMTRY_EVM_OPERATOR_<id>`, `TAMTRY_EVM_SIGNER_URL_<id>`, `TAMTRY_EVM_SIGNER_BEARER_<id>` | Generic per-chain-id form, for example `_97`. |

The server asks the signer over HTTP and **does not link a signer into its binary**. `signer/` is a separate process you can run on the same VPS for a guarded testnet: it binds to loopback, checks the bearer, and re-validates every field before it signs. A mainnet key should still live in a hardware wallet or KMS/HSM behind the same HTTP contract. The request fields are described in `server/src/signer.rs` (ed25519) and `server/src/evm_signer.rs` (EIP-712), the checklist is in `THREAT_MODEL.md`, and the setup steps are in [signer/README.md](signer/README.md). Server tests use an in-memory key that is compiled only for `cargo test`.

`limits.max_authorizations` in the server config is optional. `null` or omitting it leaves the previous behavior. A positive integer is a hard ceiling on authorization nonces this process will issue. `0` is rejected. Set a small number for a guarded beta. The signer has its own `max_signatures` ceiling, which still applies if the server cap is unset. Per-wallet and per-IP rate limits are unchanged.

## Build and test each component

### Message crate

```bash
cargo test --locked -p tamtry-message
cargo clippy --locked -p tamtry-message -- -D warnings
```

### Solana program

The program has no default cluster. Pass exactly one cluster feature.

```bash
cargo test --locked -p tamtry-solana --no-default-features --features solana-localnet
cargo test --locked -p tamtry-hook --no-default-features --features solana-localnet
cargo clippy --locked -p tamtry-solana --no-default-features --features solana-localnet -- -D warnings
cargo clippy --locked -p tamtry-hook --no-default-features --features solana-localnet -- -D warnings

# Build the two on-chain artifacts (needs the Agave toolchain). Build each one
# with its own --manifest-path: the hook links tamtry-solana as a library with
# `no-entrypoint`, and one combined workspace build would unify that feature
# into the main program too.
cargo-build-sbf --manifest-path programs/tamtry-solana/Cargo.toml \
  --no-default-features --features solana-devnet
cargo-build-sbf --manifest-path programs/tamtry-hook/Cargo.toml \
  --no-default-features --features solana-devnet
# Confirm the main build contains exactly one cluster id
scripts/check-solana-artifact.sh target/deploy/tamtry_solana.so devnet
```

Integration tests with LiteSVM need the SBF artifacts. CI builds `tamtry-solana` and `tamtry-hook` with `--features solana-localnet` and the CPI probe, downloads pinned SPL program binaries (SHA-256 checked), then runs `cargo test --locked --manifest-path tests/create-coin/Cargo.toml`. See `.github/workflows/rust.yml` for the exact steps.

### Launch server

```bash
cargo test --locked -p tamtry-launch-auth
cargo clippy --locked -p tamtry-launch-auth -- -D warnings
cargo build --locked --release -p tamtry-launch-auth
```

### Operator signer

```bash
cargo test --locked -p tamtry-signer
cargo clippy --locked -p tamtry-signer --all-targets -- -D warnings
cargo build --locked --release -p tamtry-signer
```

### Solana admin CLI

```bash
cargo test --locked -p tamtry-solana-admin --all-targets
cargo clippy --locked -p tamtry-solana-admin --all-targets -- -D warnings
cargo build --locked --release -p tamtry-solana-admin
```

The binary is `target/release/tamtry-solana-admin`. Usage is in [Solana admin CLI](#solana-admin-cli).

Setup for a single VPS is in [signer/README.md](signer/README.md). The binary listens on loopback only.


### EVM contracts

```bash
cd evm
forge build
forge test
```

### Web client

```bash
cd web
npm ci --ignore-scripts
node scripts/check-peers.mjs
npm run lint
npm run typecheck
npm test
npm run build      # static export to web/out
```

## Run locally

### 1. Web client in development

```bash
cd web
cp .env.example .env.local        # fill in public values, or set NEXT_PUBLIC_TAMTRY_DEMO=1 to browse with DEMO rows
npm run dev                       # webpack dev server at http://localhost:3000
```

`npm run dev` uses webpack so the Solana client fallbacks in `next.config.ts` apply. Next.js 16 defaults to Turbopack, which refuses to start while that webpack config is present. Development CSP allows the Next.js refresh runtime; production CSP stays hash-only.

With `NEXT_PUBLIC_TAMTRY_DEMO=1` and no chain variables you can explore the interface; wallets are never asked to sign for an unconfigured chain. A production `npm run build` rejects localhost URLs by design. After the chain variables are set, **Connect wallet** opens the wallet list and connects the wallet you pick. On Launch, an uploaded coin image opens a square crop tool before it is used as the preview.

### 2. Launch authorization server

```bash
cp server/config.example.json /path/outside/repo/config.json   # edit the placeholders
mkdir -p data && : > data/issued-nonces.bin                     # path from issued_nonce_path
export TAMTRY_SIGNER_BEARER='<token your remote signer expects>'
cargo run --locked --release -p tamtry-launch-auth -- /path/outside/repo/config.json
```

The server prints `listening` once it has loaded the config, connected to its signer(s), and opened the nonce file. It exits with a short error class (`config`, `store`, `signer`, `bind`, or `usage`) if anything is wrong. It needs a reachable remote signer for Solana and for every EVM chain you configured. For a local test, run your own signer stub that follows the field checks in `server/src/signer.rs` and `server/src/evm_signer.rs`, using a **throwaway testnet-only key**. Never reuse that key anywhere else.

Point `NEXT_PUBLIC_TAMTRY_AUTH_URL` of the web client at the server (`http://127.0.0.1:8080` for local work), and make sure `NEXT_PUBLIC_TAMTRY_AUTH_DOMAIN` and `NEXT_PUBLIC_TAMTRY_AUTH_URI` match the config `domain` and `uri`.

### 3. A local EVM chain

You can run the Foundry test suite without any network. To try the factory against a local node, start `anvil --chain-id 31337` and deploy there. The server and web client only accept the chain ids listed above, so the local node is for contract work only.

## Deploy to testnets

These are manual operator steps. The repository ships no deploy script that broadcasts transactions, on purpose. Use **testnet-only** keys and testnet funds (faucets), never keys you use elsewhere. Prefer an encrypted Foundry keystore (`cast wallet import`) or a hardware wallet over pasting a private key into a shell.

You need for each EVM testnet:

* a **deployer** account with testnet gas,
* an **operator** EOA (this key signs launch authorizations; it must be a plain EOA, not a contract, and not the fee multisig),
* a **fee multisig** address (a Safe, or for a throwaway test any other EOA different from the operator),
* the chain's wrapped native token address (WBNB or WETH9).

### BSC testnet (chain id 97)

1. Get test BNB from the BNB Chain testnet faucet.
2. Run the tests, then deploy the factory. The constructor is `(operator, multisig, wrappedNative, chainId)`:

   ```bash
   cd evm
   forge test
   forge create src/TamtryFactory.sol:TamtryFactory \
     --rpc-url <BSC testnet RPC URL> \
     --account <your foundry keystore name> \
     --broadcast \
     --constructor-args <OPERATOR_EOA> <FEE_MULTISIG> 0xae13d989daC2f0dEbFf460aC112a837C89BAa7cd 97
   ```

   Record the `Deployed to:` address. The factory reverts with `WrongChain` if the last argument does not equal the RPC's chain id.
3. From the **fee multisig** account, enable the WBNB quote with a raw-unit minimum (see [Add quote tokens](#add-quote-tokens-through-the-fee-multisig)).
4. Configure the server (a testnet-only config with just chain `97`) and set `TAMTRY_BSC_TESTNET_OPERATOR`, `TAMTRY_BSC_TESTNET_SIGNER_URL`, and `TAMTRY_BSC_TESTNET_SIGNER_BEARER`. The operator address must match the factory's `operator`.
5. Set the `NEXT_PUBLIC_TAMTRY_BSC_TESTNET_*` variables in `web/.env.local` and rebuild or restart the web client.
6. Open the launch page, choose BNB Smart Chain testnet, and launch a test coin with a small deposit.

### Base Sepolia (chain id 84532)

1. Get Sepolia ETH from a Base Sepolia faucet.
2. Deploy with the WETH9 predeploy as the wrapped native:

   ```bash
   cd evm
   forge create src/TamtryFactory.sol:TamtryFactory \
     --rpc-url <Base Sepolia RPC URL> \
     --account <your foundry keystore name> \
     --broadcast \
     --constructor-args <OPERATOR_EOA> <FEE_MULTISIG> 0x4200000000000000000000000000000000000006 84532
   ```

3. From the fee multisig account, enable `WETH9` and, if you want a stable pair, Circle test USDC `0x036CbD53842c5426634e7929541eC2318f3dCF7e` (6 decimals, so ten USDC is `10000000`).
4. Configure the server with chain `84532` and `TAMTRY_BASE_SEPOLIA_*`, then the web client with `NEXT_PUBLIC_TAMTRY_BASE_SEPOLIA_*`.

### Solana devnet

1. Install the Agave CLI, create or import a **devnet-only** keypair outside this repository, and request an airdrop: `solana config set --url devnet`, `solana airdrop 2`.
2. Generate two new program keypairs, one for `tamtry-solana` and one for the separate hook program `tamtry-hook`, and put their public keys into the source. The ids compiled into the programs must equal the ids you deploy to. The repository's ids are placeholders; nobody holds a key for the hook placeholder.

   * `programs/tamtry-solana/src/lib.rs`: `declare_id!(...)` is the main program id, and `HOOK_PROGRAM_ID` is the hook program id.
   * `programs/tamtry-hook/src/lib.rs`: `declare_id!(...)` is the hook program id. It must equal `HOOK_PROGRAM_ID`, or the hook does not compile. The hook reads the main program id from `tamtry-solana`, so it has no second copy to edit.
   * Update the ids in `tests/create-coin/tests/create_coin.rs` (`TAMTRY`, `HOOK`) if you run the LiteSVM tests against your ids.

   ```bash
   solana-keygen new --outfile <path outside the repo>/tamtry-devnet-program.json --no-bip39-passphrase   # devnet only
   solana-keygen new --outfile <path outside the repo>/tamtry-hook-devnet-program.json --no-bip39-passphrase   # devnet only
   solana address -k <path outside the repo>/tamtry-devnet-program.json
   solana address -k <path outside the repo>/tamtry-hook-devnet-program.json
   # edit the ids, then build each program on its own:
   cargo-build-sbf --manifest-path programs/tamtry-solana/Cargo.toml \
     --no-default-features --features solana-devnet
   cargo-build-sbf --manifest-path programs/tamtry-hook/Cargo.toml \
     --no-default-features --features solana-devnet
   scripts/check-solana-artifact.sh target/deploy/tamtry_solana.so devnet
   ```

3. Deploy the hook program first, then the main program. `create_coin` calls the hook program to write each coin's extra-account-metas list, so the hook must exist before the first launch. Use the same multisig as the upgrade authority of both programs: every Tamtry mint names the hook program forever, and its upgrade authority is part of the holder-books trust base (see `docs/SECURITY_REVIEW.md`).

   ```bash
   solana program deploy target/deploy/tamtry_hook.so --program-id <path outside the repo>/tamtry-hook-devnet-program.json
   solana program deploy target/deploy/tamtry_solana.so --program-id <path outside the repo>/tamtry-devnet-program.json
   ```

   The hook program has no `init` and no global config. There is nothing to configure on it after deploy.
4. Call `init(operator)` once, before you make the program immutable. A program with no upgrade authority can no longer be initialized. The multisig is the `--keypair` signer and pays for the config account. The program's upgrade authority co-signs with `--upgrade-authority` (pass the same file twice when one key fills both roles). `operator` must differ from the multisig. The program rejects `init` from anyone else, so nobody can claim the config between your deploy and your `init`. Then call `set-quote` for each quote mint (for example WSOL). Build the CLI with `cargo build --locked --release -p tamtry-solana-admin` and run the [Solana admin CLI](#solana-admin-cli). Print the transaction with `--dry-run` before you pass `--send`.
5. Create the address lookup table described in `web/scripts/address-lookup-table.md`. Run `node web/scripts/print-address-lookup-table.mjs <PROGRAM_ID>` to print the addresses and the `solana address-lookup-table` commands. Freeze the table once it is complete.
6. Configure the server: `solana.cluster = "devnet"`, `solana.program`, `solana.quotes`, `operator_pubkey`, and `signer_url`. The server only signs launch authorizations and does not need the hook id. Configure the web client: `NEXT_PUBLIC_SOLANA_CLUSTER=devnet`, `NEXT_PUBLIC_TAMTRY_SOLANA_RPC_URL`, `NEXT_PUBLIC_TAMTRY_SOLANA_PROGRAM_ID`, `NEXT_PUBLIC_TAMTRY_SOLANA_HOOK_PROGRAM_ID`, `NEXT_PUBLIC_TAMTRY_OPERATOR_PUBKEY`, `NEXT_PUBLIC_TAMTRY_SOLANA_QUOTES`, and `NEXT_PUBLIC_SOLANA_ADDRESS_LOOKUP_TABLE`.
7. Launch a test coin from the web client with a devnet wallet. The mint keypair must have an address ending in `tagc`; the web client grinds it in a same-origin browser worker (`web/workers/tagc.worker.ts`), so a launch can take a while on a slow device.

Mainnet deployment is out of scope for this guide. It additionally needs hardware-backed multisigs for the owner and fee roles, a KMS/HSM operator signer, monitoring of the operator events, and an independent security audit. See `SPEC.md` ("Before mainnet"). The admin CLI refuses a mainnet RPC unless you pass `--allow-mainnet`.

## Solana admin CLI

`tamtry-solana-admin` (`solana-admin/`) sends the admin instructions on a program that is already deployed. It does not deploy or upgrade the program. There is no default RPC and no default program id. Every write requires `--keypair`, and exactly one of `--dry-run` or `--send`. `--dry-run` signs the transaction locally, simulates it, prints it, and does not submit it. A signed dry-run transaction can still be submitted by anyone who copies the output, until the blockhash expires.

The key file is the JSON array written by `solana-keygen` (64 bytes). It must be mode `0600` or `0400`, and it must live outside this repository. The CLI never prints the secret bytes.

```bash
cargo build --locked --release -p tamtry-solana-admin
admin=target/release/tamtry-solana-admin
rpc=https://api.devnet.solana.com
program=<DEPLOYED_PROGRAM_ID>
multisig=<path outside the repo>/devnet-multisig.json
upgrade=<path outside the repo>/devnet-upgrade-authority.json
```

Read the config account. This does not take a keypair. `--mint` also prints that quote entry.

```bash
"$admin" --rpc-url "$rpc" --program-id "$program" status
"$admin" --rpc-url "$rpc" --program-id "$program" --mint <QUOTE_MINT> status
```

`status` prints `authority` (the fee multisig), `operator`, `pending_operator`, `pending_operator_at`, `paused`, `pause_renounced`, and the quote entry when you pass `--mint`. An operator of all zeros means launches are revoked.

Initialize once. The upgrade authority has to co-sign. Use the same path for both flags when one key is both the multisig and the upgrade authority.

```bash
"$admin" --rpc-url "$rpc" --program-id "$program" \
  --keypair "$multisig" --upgrade-authority "$upgrade" \
  --operator <OPERATOR_PUBKEY> --dry-run init
"$admin" --rpc-url "$rpc" --program-id "$program" \
  --keypair "$multisig" --upgrade-authority "$upgrade" \
  --operator <OPERATOR_PUBKEY> --send init
```

Whitelist a quote mint. `min-deposit` is in the mint's base units. `--enabled false` stops new launches against that mint and does not touch existing pools.

```bash
"$admin" --rpc-url "$rpc" --program-id "$program" \
  --keypair "$multisig" --mint <QUOTE_MINT> \
  --min-deposit 1000000 --enabled true --dry-run set-quote
```

Pause, resume, or permanently give up the pause switch. Only the fee multisig in the config account can call these. `renounce-pause` reverts while the protocol is paused, and it cannot be undone.

```bash
"$admin" --rpc-url "$rpc" --program-id "$program" --keypair "$multisig" --dry-run pause
"$admin" --rpc-url "$rpc" --program-id "$program" --keypair "$multisig" --dry-run unpause
"$admin" --rpc-url "$rpc" --program-id "$program" --keypair "$multisig" --dry-run renounce-pause
```

Operator rotation. `revoke-operator` clears the operator immediately. `rotate-operator` clears it and proposes a replacement that waits 48 hours. Anyone can then send `apply-operator`; the `--keypair` on that command is only the fee payer.

```bash
"$admin" --rpc-url "$rpc" --program-id "$program" --keypair "$multisig" --dry-run revoke-operator
"$admin" --rpc-url "$rpc" --program-id "$program" \
  --keypair "$multisig" --new-operator <NEW_OPERATOR_PUBKEY> --dry-run rotate-operator
"$admin" --rpc-url "$rpc" --program-id "$program" --keypair "$multisig" --dry-run apply-operator
```

A URL that contains `mainnet`, or a cluster whose genesis hash is mainnet-beta, is refused unless you also pass `--allow-mainnet`. Cleartext `http://` is accepted only for `127.0.0.1`, `localhost`, and `[::1]`. `withdraw_protocol` moves a pool's protocol fees and is not one of these config commands.

## Add quote tokens through the fee multisig

A quote token is a pair asset creators may launch against. Only the fee multisig can change the list, and changes never touch existing pools.

### EVM chains

Call `setQuote(address asset, uint256 minDeposit, bool enabled)` on the factory **from the fee multisig** (for a Safe, create a transaction in the Safe app with the factory as the target, or use `cast calldata` to produce the data):

```bash
# Enable Binance-Peg BSC-USD (18 decimals) with a minimum of 10 tokens = 10 * 10^18 base units
cast calldata "setQuote(address,uint256,bool)" \
  0x55d398326f99059fF775485246999027B3197955 10000000000000000000 true

# Enable Circle USDC on Base (6 decimals) with a minimum of 10 USDC = 10000000 base units
cast calldata "setQuote(address,uint256,bool)" \
  0x833589fCD6eDb6E08f4c7C32D4f71b54bdA02913 10000000 true

# Disable a quote (stops new launches only)
cast calldata "setQuote(address,uint256,bool)" <asset> <anyNonZeroMinOrZero> false
```

Rules enforced on-chain: only the immutable fee multisig may call it; the asset must be a contract, not the zero address, not the factory, not a coin; `enabled` requires a non-zero `minDeposit`. Fee-on-transfer tokens are rejected at launch by a balance-delta check. `minDeposit` is in raw base units, so check the token's decimals first.

### Solana

Call `set_quote(min_deposit, enabled)` with the multisig as signer and the quote mint as the account. Amounts are in the mint's base units. Match by mint address, never by symbol. The admin CLI command is `set-quote`; the flags are in [Solana admin CLI](#solana-admin-cli).

### Keep the off-chain lists in sync

After changing the on-chain list, add or remove the same address in:

1. the server config: the chain's `quotes` array (with `decimals` for EVM entries),
2. the web client: `NEXT_PUBLIC_TAMTRY_<CHAIN>_QUOTES` (then rebuild).

The off-chain lists only control what the UI and server offer. The contract is the final authority and rejects anything not enabled by the multisig.

## Emergency pause

`revokeOperator` / `revoke_operator` only stops **new launches**. Buys and sells on coins that already exist keep working. During the unaudited beta the protocol also has a full on-chain pause that stops launches, buys, and sells together.

| Chain | Who can call it | Pause | Resume | Give the switch up |
|-|-|-|-|-|
| EVM factory | The Ownable owner (starts as the fee multisig; it moves with `transferOwnership` / `acceptOwnership`) | `pause()` | `unpause()` | `renouncePause()` |
| Solana program | The fee multisig stored in the config account | `pause` | `unpause` | `renounce_pause` |

While paused, `createCoin` / `create_coin` and `swap` (buy and sell) revert with `Paused` ("Launches, buys, and sells are paused" on Solana). A second pause reverts `AlreadyPaused`. Unpausing when trading is already open reverts `NotPaused`. Anyone else reverts: `OwnableUnauthorizedAccount` on EVM, and Anchor's `has_one` multisig check on Solana.

These keep working during a pause, on purpose:

* Peer transfers of the coin. On Solana that path is Token-2022 → `tamtry-hook` → `hook_transfer`. The hook holds no pause flag. Pausing it would freeze the token, which is a different control, and it is not required to stop launches or trades. `swap` is the only buy and sell.
* Holder and creator claims, `withdrawProtocol` / `withdraw_protocol`, and the buyback crank.

`renouncePause` / `renounce_pause` is irreversible. It succeeds only while the protocol is **not** paused, so a pause cannot be locked in with nobody left who can lift it. After it, `pause` and `unpause` revert `PauseRenounced` forever, including for a later owner. Operator rotation and the quote whitelist are unchanged. `renounceOwnership` on the factory still reverts: the owner must keep the ability to revoke a leaked operator key.

Trust trade-off during beta: the owner (EVM) or the fee multisig (Solana) can freeze trading on every live pool until they unpause. That is a liveness power, not a way to move reserves. There is still no withdraw, rescue, or mint function for the owner. After an audit, call `renouncePause` / `renounce_pause` if that freeze power should no longer exist. Until the Solana programs are frozen, the upgrade authority can still replace the program; pause does not remove that. See [SECURITY.md](SECURITY.md).

EVM, from the owner:

```bash
cast send <factory> "pause()"
cast send <factory> "unpause()"
cast send <factory> "renouncePause()"
```

Solana: the fee multisig signs `pause`, `unpause`, or `renounce_pause`. The accounts are the multisig and the config PDA (`seeds = ["config"]`). Use `tamtry-solana-admin` with `--dry-run` before `--send`. The commands are in [Solana admin CLI](#solana-admin-cli).

## Security notes

* **Unaudited.** No independent audit has been done. See the warning at the top.
* Keys never belong in this repository. `.gitignore` blocks common key, seed, and `.env` patterns, but it is not a safety net. Do not commit key material, broadcast logs, or configs that contain real addresses you want to keep private.
* The operator key must live in a hardware wallet or KMS/HSM behind a signer that re-validates every request. A leaked operator key is rotated with `rotateOperator` (48-hour delay for the replacement) or stopped immediately with `revokeOperator`. On Solana the multisig uses `rotate_operator` or `revoke_operator`, and anyone calls `apply_operator` after the 48 hours. After a rotation, update `operator_pubkey` on the server and `NEXT_PUBLIC_TAMTRY_OPERATOR_PUBKEY` on the web client. Details are in `SPEC.md`.
* **Full emergency pause (beta).** The owner on EVM, and the fee multisig on Solana, can `pause` launches, buys, and sells, then `unpause` them. `revokeOperator` does not stop trading on live pools. Pausing does not freeze peer transfers, claims, or the buyback crank, and it cannot move reserves. `renouncePause` / `renounce_pause` permanently removes the switch and can be called only while trading is open. See [Emergency pause](#emergency-pause).
* The fee multisig and the Ownable owner should be Safes with a threshold of at least 2-of-3 and hardware signers.
* The server must not be reachable from the public internet except through a TLS reverse proxy.
* Keep the append-only nonce file (`issued_nonce_path`) safe and backed up. The server refuses to start without it.
* Post-quantum: launch authorizations use ed25519 (Solana) and secp256k1 (EVM) signatures, which a large quantum computer would break. Hashes are fine. See [docs/POST_QUANTUM.md](docs/POST_QUANTUM.md) for the threat model, limits, and migration plan. Tamtry is not "quantum-proof".
* Deployment checklist: upgrade authorities, hook program ID, deploy order, `init` timing, configuration, compute and the required audit are in [SECURITY.md](SECURITY.md#deployment-security-checklist).
* Report vulnerabilities privately, see [SECURITY.md](SECURITY.md).

## License

MIT, see [LICENSE](LICENSE).

Grok and the Grok logo are trademarks of SpaceX Super Intelligence LLC. The logo is used unmodified, only to credit Grok, and does not imply endorsement or sponsorship. Source: <https://x.ai/brand>.
