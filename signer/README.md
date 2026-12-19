# Tamtry operator signer

Standalone HTTP signer for **one** operator key. The launch server in `server/` never holds this key. It sends a bearer token and a JSON body; this process checks the body again and returns a signature.

Run one process per chain, on the same machine as the launch server. The listener is plain HTTP and accepts only `127.0.0.1` or `::1`. Do not publish the port. Put TLS on the launch server's reverse proxy, not on this process. A signer on another machine is reached through a local tunnel that ends on loopback (`THREAT_MODEL.md`).

This is a software signer for a guarded testnet beta on a single low-cost VPS. It is not a hardware wallet or a Safe. Before mainnet, put the operator key in a hardware wallet or HSM and keep the same HTTP checks.

## What it signs

| Chain in config | Request the server sends | Bytes that are signed |
|-|-|-|
| `solana-mainnet`, `solana-devnet`, or `solana-localnet` | `message_hex`, `payload_hex`, `fields` | The 32-byte `payload_hex` (ed25519), after it matches `authorization_hash` of the re-encoded fields |
| `56`, `97`, `8453`, `84532`, or `4663` | `scheme: eip712-secp256k1`, `digest_hex`, `domain`, `fields` | The 32-byte EIP-712 digest (secp256k1, low `s`, `v` 27 or 28), after it matches the fields |

The path is always `POST /sign`. Point the launch server at `http://127.0.0.1:<port>/sign`.

`GET /health` returns `{"status":"ok"}` and does not require the bearer. It reveals nothing else.

A request that fails a check does not consume a nonce. A nonce is appended and synced **before** the signature is returned, so a lost response cannot be signed again. The nonce file is not the server's `issued_nonce_path`. Those two files must be different. The server writes its copy before it calls this process; sharing one file makes every request look like a replay.

## Layout on one VPS

```text
internet → TLS reverse proxy → 127.0.0.1:8080  tamtry-launch-auth
                                127.0.0.1:8787  tamtry-signer   (this chain only)
```

Do not open 8080 or 8787 in the firewall. The proxy is the only public listener.

For a second chain, run a second signer on another loopback port, with its own key, bearer, config, and nonce file. Do not reuse an operator or a bearer across chains. Do not mix a mainnet chain id with a testnet chain id in the launch server; this signer already refuses every chain except the one in its config.

## Files

Nothing secret is in the config file. Copy `config.example.json` (Solana) or `config.example.evm.json` (EVM) to `/etc/tamtry/signer.json` and replace every `REPLACE_WITH_` value. The examples are not startable as shipped.

| Key | Meaning |
|-|-|
| `bind` | `127.0.0.1:<port>` or `[::1]:<port>` only. Any other address is refused. |
| `chain_id` | One of the chain ids in the table above. A decimal EVM id is a string, for example `"97"`. |
| `program` | Solana program address (base58) or EVM factory (`0x` and 40 lowercase hex digits). |
| `quotes` | That chain's quote allowlist, same encoding as `program`. At most 32. |
| `operator_pubkey` | Public key of the file you load. Solana: 64 lowercase hex chars. EVM: `0x` plus 40 lowercase hex chars. Startup fails if it does not match the key. |
| `nonce_path` | Existing file of raw 32-byte nonces. Not under a `keys/` directory. Not the server's issued-nonce file. |
| `max_signatures` | Optional ceiling. After this many signatures the process returns 503 and signs nothing new. Omit or `null` for no extra ceiling (the file still stops at 1,000,000 records). A guarded beta should set a small number. |
| `max_requests_per_minute` | Optional. Default 60. Range 1..=600. Counts every `POST /sign`, including rejected ones. |

Create the nonce file before the first start:

```bash
sudo install -d -m 0700 /var/lib/tamtry /etc/tamtry
sudo install -m 0600 /dev/null /var/lib/tamtry/bsc-testnet-nonces.bin
```

## Key and bearer

Prefer a key file. The environment is visible to the same user in `/proc/<pid>/environ`.

```bash
umask 077
openssl rand -hex 32 > /etc/tamtry/operator.hex
# The file must be mode 0600 or 0400, must not be a symlink, and must not
# sit inside the directory you start the process from.
chmod 600 /etc/tamtry/operator.hex

# Public key only. This prints one line and exits. It does not listen.
TAMTRY_SIGNER_KEY_FILE=/etc/tamtry/operator.hex \
  tamtry-signer pubkey --scheme secp256k1
# Solana uses: tamtry-signer pubkey --scheme ed25519
```

Put that public key in `operator_pubkey` and in the launch server's operator field for the same chain.

Generate a bearer the same way (printable ASCII, 16 to 256 of `A-Z a-z 0-9 . _ ~ -`). Put it only in the environment:

| Variable | Meaning |
|-|-|
| `TAMTRY_SIGNER_BEARER` | Required. Compared in constant time as a hash. |
| `TAMTRY_SIGNER_KEY_FILE` | Absolute path of the hex key. Set this **or** the next variable, not both. |
| `TAMTRY_SIGNER_KEY_HEX` | The 32-byte key as hex. Use only when a file is impractical. |

The launch server must send the same bearer. Solana uses `TAMTRY_SIGNER_BEARER`. Each EVM chain uses its own `TAMTRY_<CHAIN>_SIGNER_BEARER` (see the server README). The server's signer URL for this process is `http://127.0.0.1:8787/sign`.

## Run

From a directory that does **not** contain the key file (the binary refuses a key inside its working directory):

```bash
cd /var/lib/tamtry
export TAMTRY_SIGNER_BEARER='replace-with-a-long-random-token'
export TAMTRY_SIGNER_KEY_FILE=/etc/tamtry/operator.hex
tamtry-signer /etc/tamtry/signer.json
```

Logs are one status line per request (`status` and `route` only). The bearer, the key, the body, and the signature are not written.

A systemd unit can use `EnvironmentFile=/etc/tamtry/signer.env` with mode `0600`. Do not put that file in this repository.

## Checks before a signature

The list in `THREAT_MODEL.md` ("What the remote signer must check") is what this process enforces: bearer, re-encoded payload, pinned chain and program, canonical coin text (`7a6c` suffix on EVM; Solana `tagc` is optional), stored-form name and ticker, supply bounds, non-zero deposit, expiry in `(now, now + 600 seconds]` on this machine's clock, quote allowlist, and a fresh durable nonce.

## Build

```bash
cargo test --locked -p tamtry-signer
cargo clippy --locked -p tamtry-signer --all-targets -- -D warnings
cargo build --locked --release -p tamtry-signer
```

The release binary is `target/release/tamtry-signer`. Tests use in-memory keys and temp files. They do not read `/etc` or `keys/`.
