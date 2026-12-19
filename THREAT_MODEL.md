# Tamtry launch authorization — threat model

This note covers the launch authorization server in `server/`. It does not
claim the on-chain programs are finished. EVM launches are checked by
`evm/src/TamtryFactory.sol`. Where the spec is silent, the choice is listed
under "Open".

The operator keys are not on this machine. The server asks a remote signer.
Solana and each EVM chain use different keys and different signatures. A BSC
operator does not authorize a Base or Robinhood launch. Tests may create an
ephemeral ed25519 or secp256k1 key in memory; that code is compiled only for
`cargo test` and is not in the server binary.

## What the server signs

Solana and the EVM chains do not share a signature scheme.

Solana: the preimage is `tamtry_message::canonical_message`. The signed bytes
are `authorization_hash` of that preimage: SHA-256 of the prefix
`Tamtry Launchpad authorization-hash v2`, a `0` byte, and the preimage.
That digest is 32 bytes. A signature over the raw preimage does not verify.
The signature is 64-byte ed25519.

Each EVM chain (Robinhood 4663, BSC 56, BSC testnet 97, Base 8453, Base
Sepolia 84532): the signed bytes are the EIP-712 digest from
`tamtry_message::eip712_digest`, the same encoding as
`TamtryFactory.hashLaunch`. Domain name `Tamtry Launchpad`, version `"1"`,
`chainId` from the launch request, verifying contract that chain's factory.
There is no default of 4663. `EIP712_CHAIN_ID` stays only as the Robinhood
constant for existing vectors. The type string is
`Launch(address creator,address coin,address pairAsset,string name,string ticker,string uri,uint256 supply,uint256 pairDeposit,uint256 expiry,bytes32 nonce)`.
`uri` is an EIP-712 string, hashed as `keccak256(bytes(uri))`. `salt` is not
in that hash. The coin address is. Two different URIs are two different
digests. Changing only the chain id, or only the verifying contract, changes
the digest. The signature is 65-byte secp256k1 `(r || s || v)` with `v` in
`{27, 28}` and `s` in `[1, n/2]`. The server rebuilds the digest for that
chain's id and factory, including the metadata URI, and returns it only after
the signature recovers that chain's configured 20-byte operator. It does not
sign `canonical_message`, `authorization_hash`, or raw JSON for an EVM chain.
The web client rebuilds the same digest from the selected chain's id and
factory. It does not trust a digest or chain id echoed by the server alone.

The Solana chain id is cluster-specific: `solana-mainnet`, `solana-devnet`, or
`solana-localnet`. The program is compiled with exactly one of those features
and has no default, so a build that names zero clusters or two clusters does
not compile. The server's `solana.cluster` and the site's
`NEXT_PUBLIC_SOLANA_CLUSTER` must name that same cluster. Each cluster must
use a separate operator key. A signature made for one cluster does not
authorize another, and a key that signs for one cluster must not be configured
for a second cluster. The remote signer refuses a Solana chain id other than
the one in that config. A Solana-pinned signer refuses every EVM id, including
`4663`, `56`, `97`, `8453`, `84532`, and the `eip155:` spellings. It never
falls through to an EVM signer.

Before any deploy, build with that one feature and confirm the artifact:

```
cargo-build-sbf --manifest-path programs/tamtry-solana/Cargo.toml \
  --no-default-features --features solana-mainnet
cargo-build-sbf --manifest-path programs/tamtry-hook/Cargo.toml \
  --no-default-features --features solana-mainnet
scripts/check-solana-artifact.sh target/deploy/tamtry_solana.so mainnet
```

Use `solana-devnet` or `solana-localnet` for those clusters. The script checks
that the `.so` contains that chain id and neither of the other two. Do not
deploy an artifact that fails the check. Tests and the local LiteSVM harness
pass `--features solana-localnet` the same way. The hook program carries no
chain id (it never sees the authorization message), so the script does not
apply to it. Build each program with its own `--manifest-path`: the hook links
`tamtry-solana` as a library with `no-entrypoint`, and a combined build would
unify that feature into the main program.

### Transfer-hook boundary

Every Tamtry mint names the separate `tamtry-hook` program as its Token-2022
transfer hook, permanently (the hook authority is revoked in `create_coin`).
The holder books live in `tamtry-solana`. The hook forwards a wallet transfer
to `tamtry-solana::hook_transfer`, signed by its `["hook-authority"]` PDA, and
skips the call while the pool is busy inside a `swap`, so no call re-enters
`tamtry-solana`.

* A direct or spoofed `Execute` fails: Token-2022 sets the `transferring` flag
  on both token accounts only while it runs this mint's hook, and the hook and
  `hook_transfer` both require it.
* Only the hook program can sign for `hook-authority`. `hook_transfer` also
  re-derives the holder and pool PDAs from the token accounts and the mint,
  and checks that the mint's hook is `HOOK_PROGRAM_ID`.
* Only `create_coin` can write a mint's extra-account-metas list: the hook
  requires the Tamtry config PDA as signer.
* The hook program's upgrade authority is in the trust base. A malicious hook
  upgrade could pass a false amount into `hook_transfer` during a real
  transfer and skew the holder books, or block every coin transfer. Use the
  same hardware-backed multisig as the main program's upgrade authority, and
  treat a hook upgrade with the same care.

The preimage also contains SHA-256 of the metadata URI. The URI has to be
`https://` or `ipfs://`. It cannot contain `@`, whitespace, a double quote,
angle brackets, a backslash, or a backtick. Expiry has to satisfy
`now < expiry <= now + 900` seconds. The server still issues a 10-minute
signature. The extra five minutes are only for clock skew.

The Solana program rebuilds the preimage from the `create_coin` accounts and
arguments (cluster chain id, its program id, creator, mint, pair, name,
ticker, URI hash, supply, deposit, expiry, nonce) and hashes it the same way. It then
requires exactly one earlier ed25519 precompile instruction whose layout is
fixed: one signature, padding `0`, every offset index `u16::MAX` (this
instruction), signature at byte 16, operator key at byte 80, and the 32-byte
hash at byte 112. A second signature, a second ed25519 instruction, or an
offset that points at another instruction is rejected. The one-ed25519-instruction
rule means another instruction that also needs the precompile cannot share this
transaction; that composability limit is intentional. The precompile checks
the signature; the program checks that the precompile was aimed at this hash
and this operator. A signature over any other chain, program, creator, coin,
pair, name, ticker, supply, deposit, expiry, or nonce is a different hash and
fails on Solana.

EVM addresses in the login commitment are still 32-byte words, with the
20-byte address in the last 20 bytes. That padding is not what EIP-712 signs.
The factory hashes 20-byte addresses. `pair_deposit` on every EVM chain is a
uint256 decimal string of raw token base units. The factory does not call
`decimals()`. Solana deposits still have to fit in `u64`. The factory
enforces the same 900-second maximum as the server. `createCoin` requires
`block.timestamp < expiry && expiry <= block.timestamp + MAX_AUTH_TTL`, and
`MAX_AUTH_TTL` is 900. `block.timestamp >= expiry` reverts
`AuthorizationExpired`. An expiry more than 900 seconds ahead reverts
`AuthorizationTtl`. The comparison uses `expiry - block.timestamp` after the
expiry check, so `block.timestamp + 900` cannot wrap and widen the window.
The server still issues a 10-minute signature and accepts
`now < expiry <= now + 900`. The remote signer uses 600 seconds on its own
clock. The web client rejects an expiry outside that 600-second issue window
and is not loosened past 900. Routine rotation is `rotateOperator`. In one transaction it revokes the
current operator and then proposes the replacement on a fresh 48-hour clock.
Launches pause until anyone calls `applyOperator`: `createCoin` reverts
`NoOperator` before `SignatureChecker` while `operator` is `address(0)`.
`proposeOperator` does not keep the old key live. It succeeds only when
`operator` is already `address(0)` and reverts `OperatorStillActive`
otherwise. After `revokeOperator`, `proposeOperator`, the delay, and
`applyOperator` still install a replacement. `revokeOperator` stops new
launches when no replacement is chosen yet. It sets `operator` to
`address(0)` and cancels any pending proposal. It does not stop buys and
sells. `pause` and `unpause`, called by the Ownable owner, are the full
emergency switch for launches and for `swap` on every coin. A failed `ecrecover` also
returns `address(0)`, so a revoked operator must not be treated as a recovered
signer. `applyOperator` cannot install `address(0)` or an account that has
code. After apply, signatures from the old operator revert `BadAuthorization`.
`renounceOwnership` always reverts `RenounceDisabled`. Ownership moves only
through `transferOwnership` and `acceptOwnership`. A leaked operator key does
not require a new factory. The owner calls `rotateOperator`, or revokes and
then proposes, so the old key stops immediately, then waits 48 hours to
install the replacement. Quote whitelist changes stay on the fee multisig.
The operator key is different from every Solana cluster key.
This server and the web client check a 65-byte secp256k1 EOA signature,
`v` in `{27, 28}`, low `s`. EIP-1271 is out of scope. There is no contract-wallet
configuration and no `eth_call` to read code or to verify a contract signature.
The configured operator must be an EOA that matches the on-chain operator.
The factory rejects an account with `code.length != 0` in the constructor,
in `_checkOperatorCandidate`, and again in `applyOperator`, so a contract
deployed later at that address cannot be installed. The metadata URI
is inside the EIP-712 digest. The server still rejects a URI that fails
`metadata_uri_allowed` before it asks for a signature. The factory uses that
same rule.

## Attacks

### Replay of an operator signature

The message includes a 32-byte nonce and an expiry 10 minutes out. The server
stores every nonce it issues and will not sign that nonce again. Solana stores
the nonce in a `nonce` account and rejects a second use. After expiry the
Solana program rejects the message even if the nonce was never used.

A lost HTTP response cannot be fetched again. The challenge is single-use and
the name stays reserved until the signature expires. The creator asks for a
new challenge after that. Open: the server does not store the operator
signature for retry.

### Cross-chain replay

A Solana message contains the ASCII chain id of one cluster and the Solana
program id. An EVM authorization is an EIP-712 digest for one numeric chain
id and that chain's factory. The Solana program rebuilds its own preimage, so
an EIP-712 signature does not authorize `create_coin`. The factory rebuilds
its own digest. `createCoin` reverts `WrongChain` when `block.chainid` is not
the constructor pin, so an ed25519 signature does not authorize `createCoin`.
A signature made for BSC (chain id 56, factory A) does not verify on Base
(8453) or Robinhood (4663): the domain chain id and the verifying contract
both differ, and Foundry covers that replay. Each `EvmRemoteSigner` is pinned
to one chain id and one factory. `policy_ok` requires both. A signer pinned
to 56 rejects 8453 and 4663 even when the factory bytes match. It never falls
back to another chain's signer or to Solana ed25519. Login for Robinhood
stays the decimal `4663`. New chains use `eip155:<id>` for the login Chain ID
and the commitment. One chain does not accept both spellings. A login for
`eip155:56` does not authorize a launch on 8453 or 4663.

The 60-minute name rule is also cross-chain, but only after a watcher marks
the launch confirmed. A signature alone does not start the 60 minutes.

### Front-running a reserved name

The creator signs a SIWS-style (Solana) or EIP-4361 (every EVM chain) challenge.
The challenge is bound to chain, creator, coin, pair, normalized name,
ticker, supply, and deposit. A signature for wallet A cannot authorize wallet
B, and it cannot be retargeted at another name or coin.

Once the server reserves a name, a second creator gets no signature until the
reservation expires (10 minutes) or, after a confirmed launch, until 60
minutes have passed. The on-chain message also binds the creator and the coin,
so submitting someone else's signature creates their coin, not yours.

Someone who can read the creator's challenge signature on the wire could spend
it once, as that creator, for the launch already bound into the message. TLS
on the public side is what hides that signature. This process speaks plain
HTTP and must sit behind a reverse proxy.

### Nonce reuse

Challenge nonces and authorization nonces share one set. Each entry carries
the expiry of the message it was issued for. A value still in the set is
refused. After that expiry the entry is deleted, so a busy server cannot hit
the 1_000_000 cap and stick. Reuse after expiry does not revive an old
message: the program rejects an expired authorization, and this server rejects
an expired challenge. The Solana nonce account remains the once-only guard. If
the expired authorization was included on chain, that account already exists
and a later signature that reuses the nonce fails there.

The remote signer must keep its own nonce set. That set is part of the signer
interface, not an optional extra. Both this server and the external HTTP
signer persist every issued authorization nonce, or every signed digest,
across restarts and refuse a nonce they have already issued. A lost HTTP
response must not be signed again for the same nonce. A compromised or buggy
server must not be able to make the signer sign a repeated nonce.

This server's durable copy is `issued_nonce_path` (override
`TAMTRY_ISSUED_NONCE_PATH`), an append-only file of raw 32-byte records.
Solana and every EVM chain share that one file. The server appends and syncs the
authorization nonce before it asks the signer. Startup fails closed when
signing is enabled and the path is missing, not writable, not loadable, or
not a whole number of distinct records. The file holds no secrets and must
not be placed under `keys/`. The JSON store still drops expired nonces so
the one-million cap cannot stick. That purge does not remove the append-only
record. The in-memory set inside the EVM signer client is only a same-process
guard. It does not replace this file, and this file does not replace the
external signer's own store. A policy failure inside the external signer
does not burn a nonce there. A timeout after that signer may already have
signed does burn the nonce here, because the bytes were synced first.

### Race on the same name

Check-and-reserve runs under one mutex, including the nonce insert. Concurrent
requests for one normalized name produce one reservation. The loser is told
only `forbidden`.

The lock is in-process. Two server processes on one store file can both sign.
Run a single process per store file.

### Name squatting and DoS

- Per-IP and per-wallet fixed windows. Wallet limits apply only after the
  creator signature verifies, so a third party cannot burn a victim's budget.
- At most 10 open reservations per wallet (the config cannot set this higher).
- At most 10 outstanding challenges per IP, and 10_000 challenges in total.
- Challenge lifetime is at most 5 minutes. A challenge does not reserve a name.
- Request body at most 16 KiB in config, default 8 KiB. Header cap 4 KiB.
  Read and signer timeouts are capped at 10 seconds.
- At most 64 connections are handled at once.
- Unknown `Origin` values are rejected and not reflected. `*` is not a legal
  origin. There is no cookie session.
- Restarting the process resets only what is not on disk. Rate-limit buckets,
  confirmed launches, and unexpired nonces are in the JSON store. Authorization
  nonces already sent to a signer are in the issued-nonce file and are not
  dropped on restart or on expiry.

An attacker who controls many wallets can still reserve many names, up to the
per-wallet cap, until each reservation expires. That is the remaining squat
window: 10 names per wallet for 10 minutes.

### Key compromise

The operator keys are not in this process, not in the config example, and not
written by the server. Solana sends a bearer from `TAMTRY_SIGNER_BEARER` and
accepts a signature only if it verifies under the configured ed25519 public
key. Robinhood uses `TAMTRY_ROBINHOOD_SIGNER_BEARER` when that variable is
set, otherwise the Solana bearer, and accepts a signature only if secp256k1
recovery matches the configured 20-byte operator. BSC, Base, and the testnets
require a dedicated bearer. They do not reuse the Solana bearer. That address
is a different key from every Solana cluster key and from every other EVM
chain.

If a bearer leaks, the thief can ask that signer to sign until the signer
refuses them. The signer must check the bearer with a constant-time compare
and must re-check every field itself. On Solana the multisig calls
`revoke_operator` (immediate stop) or `rotate_operator` (immediate stop plus a
48-hour proposal that anyone completes with `apply_operator`). The factory operator is rotated with `rotateOperator`. That call revokes the
current key in the same transaction, so launches stop immediately, then starts
a fresh 48-hour proposal. `proposeOperator` reverts `OperatorStillActive`
while an operator is still live. The owner can also call `revokeOperator`
with no replacement. Revoke clears any pending proposal that was set while
the operator was still live, sets `operator` to `address(0)`, and `createCoin`
reverts `NoOperator` before `SignatureChecker`. Re-enabling still takes 48
hours. After `applyOperator`, old signatures are invalid. A leaked EVM key
does not require a new factory. `renounceOwnership` always reverts, so the
owner cannot discard revoke and rotation. `pause` can still freeze launches,
buys, and sells until `unpause`. That is a liveness power held by the owner
on EVM and by the fee multisig on Solana. `renouncePause` /
`renounce_pause` removes it permanently and reverts while trading is
paused. This server cannot revoke a signature that already left.

The Ownable owner and the fee `multisig` must each be a Safe, or an
equivalent multisig, with a threshold of at least 2-of-3 and signers on
hardware keys. Watch `OperatorRevoked`, `OperatorProposed`,
`OperatorProposalCanceled`, `OperatorApplied`, and the ownership-transfer
events. A compromised owner or fee multisig is an operational failure. The
contract cannot remove that risk. What the code does constrain: the Ownable
owner has no function that moves funds. `TamtryFactory` has no withdraw, no
rescue, and no fee claim. `setQuote` checks `msg.sender` against the immutable
fee `multisig`, not against `owner()`. `TamtryCoin` is not Ownable. Its
`feeMultisig` is the factory's immutable multisig, and `withdrawProtocol`
accepts only that address. The owner cannot move coin reserves or quote tokens.
The owner can pause trading. Watch `TradingPaused`, `TradingUnpaused`, and
`PauseAuthorityRenounced` the same way as the operator events. A pause does
not transfer balances.

The watcher token (`TAMTRY_WATCHER_TOKEN`) can confirm only a live
reservation: the same chain, the same coin, and the same normalized name and
ticker, and only while that reservation has not expired. A confirm with no
matching reservation does not start the 60-minute block. A second confirm
inside that window does not move `confirmed_at` later. Treat the token like a
credential. It is compared as a hash, in constant time, and it is not in the
config file.

### Server compromise

An attacker who can run code here can read the bearer token from memory and
ask the signer for signatures until the signer says no. They cannot pull the
operator key out of this process if it was never here. They can read the store
file (pending names, creator addresses, nonces). The file is created mode
`0600`. Do not put it under `keys/` or in a backup that is world-readable.

They still cannot satisfy the Solana program with a signature from a different
key, a different program id, or an expired message. With the watcher token
they can confirm a name that already has a live reservation. They cannot use
that token to block a name that was never reserved, or to extend a block that
already started.

## What the remote signer must check

`signer/` is a loopback implementation of the checks in this section, for one chain and one key. The launch server does not link that crate. A hardware wallet or KMS/HSM can replace the process later if it speaks the same HTTP body and still performs these checks. Setup is in `signer/README.md`.

Solana and each EVM chain are separate signers. A Solana key must not sign an
EVM payload, and an EVM key must not sign a Solana preimage. Two EVM chains
must not share an operator. One process must not mix mainnet ids (56, 8453,
4663) with testnet ids (97, 84532).

### Solana

The server sends `POST` JSON: `message_hex`, `payload_hex`, and `fields`.
Before signing, the signer must:

1. Constant-time compare the bearer token. Reject a missing or wrong token.
2. Re-encode `fields` with the shared layout (domain `Tamtry Launchpad`,
   version 2, chain id, 32-byte program, creator, coin, pair, name, ticker,
   metadata URI, supply, deposit, expiry, 32-byte nonce) and require those
   bytes to equal `message_hex`. Compute `authorization_hash` of that preimage
   and require it to equal `payload_hex`.
3. Allow only the one Solana chain id this key is for (`solana-mainnet`,
   `solana-devnet`, or `solana-localnet`). Reject `4663`, `56`, `97`, `8453`,
   `84532`, every `eip155:` id, and every other chain id. The metadata URI
   must be `https://` or `ipfs://` and cannot contain
   `@`, whitespace, a double quote, angle brackets, a backslash, or a backtick.
4. Require the coin text to be the canonical base58 encoding of the coin key. A `tagc` suffix is optional vanity and is not required.
5. Require the stored-form name and ticker: name is trimmed printable ASCII,
   lowercased, length 1..=32; ticker is `A-Z` and `0-9`, length 1..=10.
6. Require supply in `1_000_000..=1_000_000_000_000` and a non-zero deposit
   that fits in `u64`.
7. Require expiry in `(now, now + 600 seconds]`. Use the signer's own clock.
8. Require a fresh 32-byte nonce in the signer's own set. That set must
   persist across restarts. Refuse a nonce that was already issued. This is
   required. Do not keep it only in memory. A policy failure does not burn a
   nonce. Persist the nonce before returning a signature, so a lost response
   cannot be signed again.
9. Require the pair asset on the signer's own whitelist copy.
10. Sign only the 32-byte `payload_hex` with the ed25519 operator key. Do not
    sign `message_hex`. Do not log the bearer, the message, or the signature.

The on-chain operator is a single ed25519 public key. A multisig has to be
enforced inside the signer (M-of-N approval, then one ed25519 signature from
the key the program stores). This server does not implement that policy.

### EVM

One remote signer per chain. The server sends `POST` JSON with `scheme`
`eip712-secp256k1`, `digest_hex`, a domain (name, version `"1"`, that chain's
numeric id, that chain's factory), and the launch fields. The domain chain id
is the signer's pin, never a hardcoded 4663. Before signing, the signer must:

1. Constant-time compare the bearer token. Reject a missing or wrong token.
2. Rebuild the EIP-712 digest from the fields, including `uri` as
   `keccak256(bytes(uri))`. Require it to equal `digest_hex`. Do not trust a
   precomputed digest alone. Two metadata URIs must not share a digest. The
   URI must be `https://` or `ipfs://`, with a non-empty remainder, length
   1..=200, bytes in `0x21..=0x7e`, and none of `@`, `"`, `<`, `>`, `\`, or
   a backtick.
3. Allow only this signer's pinned chain id and pinned factory. Refuse every
   Solana chain id, every other EVM chain id, and a factory that is not the
   pin. A signer for 56 refuses 8453 and 4663 even if the factory bytes match.
4. Require the coin text to end in `7a6c`, case-sensitive, and require the
   last two bytes to be `0x7a`, `0x6c`. The display form must be `0x` plus the
   lowercase hex of those 20 bytes.
5. Require the stored-form name and ticker, same rules as Solana.
6. Require supply in `1_000_000..=1_000_000_000_000` whole tokens. Require a
   non-zero deposit that fits in uint256. Do not reduce it modulo `2^64`.
7. Require expiry in `(now, now + 600 seconds]` on the signer's own clock.
   The factory accepts up to 900 seconds (`MAX_AUTH_TTL`) and reverts
   `AuthorizationTtl` past that. This signer must not issue past 600.
8. Require a fresh 32-byte nonce in the signer's own durable set. Persist
   every issued nonce, or every signed digest, across restarts and refuse a
   repeat. This is a requirement of the signer interface, not optional. The
   append-only file in this server does not replace it. A request that fails
   policy does not burn a nonce. A timeout after the signer may already have
   signed does. Do not keep the set only in memory.
9. Require the pair asset on this chain's own quote list. `decimals` in
   config are metadata for the client. The signer and the factory both use
   raw token base units and do not assume 18. Base Circle USDC is 6 decimals
   (`10000000` for ten tokens). BSC-USD and BSC-peg USDC are 18 decimals.
   BSC-USD is Binance-Peg, not official Tether USD₮. BSC "USDC" is Binance-Peg,
   not Circle native USDC. Do not whitelist USDbC
   `0xd9aAEc86B65D86f6A7B5B1b0c42FFA531710b6CA`. The intended go-live
   `setQuote` list is in `SPEC.md`. Those addresses are not a compiled
   whitelist. The fee multisig calls `setQuote` after deploy. Testnets stay
   in the code allowlist and stay unconfigured in production.
10. Sign only the 32-byte EIP-712 digest with the EVM operator key. Do not sign
    `canonical_message`, `authorization_hash`, or raw JSON. Return 65 bytes,
    low `s`, `v` in `{27, 28}`. Do not log the bearer, the digest, or the
    signature.

The factory operator is replaced with `rotateOperator`. That revokes the
current key immediately and proposes the new EOA on a fresh 48-hour clock.
Launches pause until `applyOperator`. `proposeOperator` does not leave the
old key live: it reverts `OperatorStillActive` until `operator` is
`address(0)`. A contract operator is rejected on chain. After apply,
signatures from the old key are invalid. A leaked key does not require a new
factory. The owner and the fee multisig must be Safes (at least 2-of-3,
hardware signers). The owner cannot move funds. `renounceOwnership` reverts.
This process does not hold that key. Each EVM chain is the same shape: if
its operator address and signer URL are unset, that chain's signing stays
off and the other chains can still start. If either is set, startup requires
the operator, the URL, a bearer, and the factory for that chain. A shared
operator across two EVM chains is refused. A mainnet id mixed with a testnet
id in one process is refused.

## Network

- Inbound TLS is the reverse proxy. This listener is HTTP. The proxy should
  set or forward `Strict-Transport-Security`. The server sends HSTS,
  `nosniff`, `DENY` framing, `no-store`, and a locked-down content security
  policy. Browsers honor HSTS only on the HTTPS response they actually see.
- `trusted_proxy` is optional and is a single IP. `X-Forwarded-For` is read
  only when the TCP peer is that address, and only the rightmost hop is used.
  Every other peer is rate-limited as itself; a client-supplied header is
  ignored. The proxy must append the client it accepted as that one hop, and
  the proxy must rate-limit too. This process cannot see a flood the proxy
  has already accepted.
- Allowed browser origins are an exact list. There is no wildcard.
- Outbound signer calls are plain HTTP without credentials in the URL, and
  the bearer is sent in a header. The server therefore only talks to a signer
  on this machine: every signer URL (Solana and each EVM chain, from the file
  or the environment) must be `http://127.0.0.1:port/path`,
  `http://[::1]:port/path`, or `http://localhost:port/path`, with an explicit
  port and no userinfo. Any other URL, including `https://` (this client has
  no TLS), makes startup fail. At connect time the resolved address must also
  be loopback, so a `localhost` entry that points elsewhere is refused. To use
  a signer on another machine, run a local TLS client tunnel (for example
  stunnel or an mTLS sidecar) on loopback and point `signer_url` at it.

## Logs and responses

Clients get `bad_request`, `unauthorized`, `forbidden`, `rate_limited`,
`payload_too_large`, or `unavailable`. Logs are a status code and a static
route name. Names, addresses, signatures, nonces, bearer tokens, and internal
error variants are not written to logs or error bodies.

## Open

- SIWS chain id in the login message is `solana:mainnet` unless the cluster
  says otherwise. The authorization message uses `solana-mainnet`,
  `solana-devnet`, or `solana-localnet`, which is what the program checks.
  Those are different strings on purpose.
- The login commitment still left-pads an EVM address to 32 bytes. The
  EIP-712 digest does not. The commitment hashes a Solana deposit as 8-byte
  little-endian and an EVM deposit as 32-byte big-endian. Robinhood login
  chain id stays `4663`. Other EVM chains use `eip155:<id>`.
- Per-asset minimum deposit is set on chain by the multisig. The server
  rejects a zero deposit and does not know the per-asset minimum.
- The watcher token confirms a live reservation only. It cannot block an
  arbitrary name or extend an existing 60-minute window. There is no chain
  watcher in this repo; call `ChainWatcher` or `POST /v1/launch/confirm`.
- One process per store file. The mutex does not cross processes.
- Clock skew. Expiry is the server clock. Solana and `TamtryFactory` both
  check the chain clock and reject an expiry more than 900 seconds ahead. The
  host should use NTP. A watcher timestamp has to fall between the
  reservation's issue time and the server's current time. An earlier value
  is rejected, so it cannot shorten the 60-minute window. The stored time
  is never earlier than the reservation was issued.

## Run

```
export TAMTRY_SIGNER_BEARER='replace-with-signer-bearer'
export TAMTRY_WATCHER_TOKEN='replace-with-watcher-token'
export TAMTRY_OPERATOR_PUBKEY='replace-with-64-hex-chars'   # optional override
export TAMTRY_SIGNER_URL='http://127.0.0.1:9/sign'          # optional override
cargo run -p tamtry-launch-auth -- server/config.example.json
```

The example file is not runnable until the placeholder addresses and the
operator public key are replaced. Create `issued_nonce_path` as an empty
file before start (`data/issued-nonces.bin` in the example) and keep it mode
`0600`. `TAMTRY_ISSUED_NONCE_PATH` overrides that path. Startup refuses to
sign if the file is missing, not writable, or not a sequence of distinct
32-byte records. Do not put the bearer, the watcher token, or this file
under `keys/`. Signing stays off for every EVM chain until that chain's
factory, numeric chain id, operator, quote list, and dedicated remote signer
are set. A partial pair (operator without URL, or URL without operator) is
refused at startup. A bearer alone does not turn signing on. Robinhood keeps
its env aliases (`TAMTRY_ROBINHOOD_OPERATOR`, `TAMTRY_EVM_OPERATOR`,
`TAMTRY_ROBINHOOD_SIGNER_URL`, and the `4663` forms). If two Robinhood aliases
disagree, startup fails. New chains use their own vars (`TAMTRY_BSC_*`,
`TAMTRY_BASE_*`, `TAMTRY_BSC_TESTNET_*`, `TAMTRY_BASE_SEPOLIA_*`, or
`TAMTRY_EVM_*_<chain id>`) and must not reuse the Solana bearer. Two
configured EVM chains must not share an operator. One process must not mix
mainnet ids with testnet ids. The factory pins `block.chainid` at deploy
time. The server allowlist is configuration, not a bytecode constant.
`cargo test` and `cargo build` do not contact a chain.
