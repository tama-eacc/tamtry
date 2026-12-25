# Tamtry Launchpad: program specification

Status: accepted. The Solana program slice lives in `programs/tamtry-solana` (swap, holder books, and Token-2022 metadata on the mint) and `programs/tamtry-hook` (the coins' transfer hook). Nothing is deployed to mainnet. This specification has not been independently audited.

This document fixes how the program works. If it conflicts with a later design decision recorded below, the later decision wins.

## Status and decisions

Design decisions of 2026-11-13. The four items below override any older sentence in this document that conflicts with them.

* The Token-2022 transfer hook and metadata on the mint are installed in `create_coin`. The hook program is the separate `tamtry-hook` program (`HOOK_PROGRAM_ID`; changed 2026-12-08, it used to be the Tamtry program itself, which made every swap a re-entrant CPI). The hook authority, metadata-pointer authority, metadata update authority, mint authority, and freeze authority do not exist after that transaction.
* The remainder of the integer split of the fee goes to the buyback-and-burn share, not to the launchpad. The launchpad, dev, and holder shares never exceed 40% of the fee, at any amount. The four shares always sum exactly to the fee that was taken.
* The program does not accept gas lamports and does not wrap SOL. Wrapping to WSOL, when used, is a separate earlier transaction by the creator. See the decision of 2026-11-16.
* The operator key, which signs the cross-chain cooldown message and the launch authorization for a one-time Solana mint keypair, must be a multisig or a hardware wallet. It is kept separate from any server host.

Design decision of 2026-12-19. This item overrides any older sentence in this document that still requires a Solana `tagc` suffix.

* A Solana mint is a one-time ed25519 keypair generated in the launcher. The `tagc` suffix is optional vanity. The operator signs any valid canonical Solana mint address. The program still checks the mint address in the authorization message.

Design decisions for the swap slice, 2026-11-13:

* The holder fee from a swap that triggers a checkpoint is distributed after the trader's checkpoint. A buyer uses the weight after the transaction. A seller has already been reduced before the fee is distributed.
* The transfer hook settles both the sender and the receiver on a transfer. A balance increase moves the hold start to the balance-weighted average (changed 2026-12-08; it used to reset to 1×). A balance decrease does not change the clock. The receiver does not inherit the sender's clock. Since 2026-12-08 the record tracks the owner's associated coin account only, and `swap`, `claim_holder`, the hook, and `sync_holder` reconcile it with that account first (see "Holders").
* The holder index scale is 10^18. Index dust stays in the holder pot and does not move to another share. Claims round down and the pot never goes negative.
* One crank spends min(max_in, vault balance) in one go, or reverts. A `max_in` of 0 is rejected. A pair token with a transfer fee fails the vault check.

2026-11-13: first-time recipients are opened by the permissionless `open_holder` instruction (the payer pays rent and the record starts neutral). The Tamtry app calls it before every transfer.

2026-11-16: the `create_coin` transaction no longer carries the full authorization message or the WSOL wrapping, because that packet exceeded 1232 bytes. The program recomputes a SHA-256 over the prefix `Tamtry Launchpad authorization-hash v1`, one `0` byte, and the canonical encoding. It then requires exactly one preceding ed25519 instruction over those 32 bytes. The offsets must point at that same instruction (`u16::MAX`). The nonce, expiry, and the binding to creator, mint, chain, and fixed parameters are unchanged. Wrapping SOL into WSOL moves to an earlier transaction that only funds the creator's own WSOL account. If the create-coin transaction fails, the creator closes that account and the lamports return. No funds are lost.

## What is fixed

* One launch creates one coin on one chain. No instruction touches two chains.
* The trade fee is 3% of the pair asset, inside the pool. 97% of the swap value stays in the pool.
* Of the fee: 20% launchpad, 20% coin dev, 30% holders, 30% buyback then burn. The creator does not choose the weights.
* No share exceeds 40% of the fee. The numbers above already meet that limit. After the rounding remainder goes to the buyback, the amounts received by the launchpad, dev, and holders still never exceed 40% of the fee, at any amount.
* A Solana mint is a one-time ed25519 keypair. A `tagc` suffix is optional vanity. It is used once, then discarded. Not `createAccountWithSeed`.
* An EVM coin contract address ends exactly in `7a6c` and is created with CREATE2.
* One pair asset from that chain's whitelist.
* Launch liquidity cannot be withdrawn. There is no function that mints more. The mint authority is revoked in the creation transaction.

## One Solana program, one factory per EVM chain

There is one Solana program, and one Tamtry factory per EVM chain. Each factory has its own address, its own operator, its own fee Safe, its own wrapped native token, and its own whitelist. They do not call each other and do not read another chain's balances. The same name on two chains is still two coins.

| Chain | Program | Job |
|---|---|---|
| Solana | One Tamtry program | Creates the mint, holds the pool, takes the fee, pays claims. |
| Robinhood Chain, id 4663 | One Tamtry factory | Creates coin contracts and pools on that chain only. The wrapped native is WETH. |
| BNB Smart Chain, id 56 | One Tamtry factory | Same. The wrapped native is WBNB. Gas is paid in BNB. |
| BSC testnet, id 97 | One Tamtry factory | In the code allowlist. Not configured in the production env, so the UI does not advertise it and signing stays off. |
| Base, id 8453 | One Tamtry factory | Same. The wrapped native is WETH9. Gas is paid in ETH. |
| Base Sepolia, id 84532 | One Tamtry factory | In the code allowlist. Not configured in the production env. |

The thing that cannot be faked is the program address on that chain. The address suffix is only a visual brand.

## Identity and the 60-minute gap

The same coin means the same name and ticker.

* Ticker: ASCII letters `A–Z` and digits `0–9`, length 1 to 10, stored in upper case.
* Name: printable ASCII, length 1 to 32, trailing spaces removed. Comparison ignores case.
* Image, description, and metadata URI are not part of the identity.

On each chain, the program stores the last launch time for that name and ticker pair. A launch is rejected if 60 minutes have not passed since the previous timestamp. The clock is the chain clock: the Solana Clock, or `block.timestamp` on an EVM chain. The minimum gap is 3600 seconds.

The cross-chain rule cannot be read by the program on the other chain. What closes that gap is the authorization signature below. The launchpad server refuses to sign the same name within 60 minutes of a **successful** launch on any chain. If a transaction fails and never lands in a block, the name reservation only lasts until the signature expires, which is 10 minutes, not 60.

Ten coins at once is ten authorizations and ten transactions. Their names and tickers must differ. Each is still one chain.

## Launch authorization

The create-coin instruction fails without a signature from the launchpad operator. Solana and the EVM chains use different schemes and different operator keys. Each EVM chain also uses its own operator key: the BSC key does not sign for Base or Robinhood. The SHA-256 hash description, the message version, the URI inside the hash, the 900-second window, and ed25519 in this section describe the Solana program. The EVM EIP-712 scheme is in the next subsection.

The message content bound by the signature:

* domain `Tamtry Launchpad`, plus the chain id, plus the program address on that chain
* message version
* creator wallet
* address of the coin to be created
* pair asset address
* normalized name and ticker
* supply amount
* pair deposit amount
* expiry time
* nonce

The operator signs a 32-byte hash of that message, not the raw message. A version 2 message includes the SHA-256 of the metadata URI. The URI must be `https://` or `ipfs://`. The Solana chain id is `solana-mainnet`, `solana-devnet`, or `solana-localnet`, one per program build, and each cluster uses its own operator key. The expiry must be within 900 seconds of the chain clock. The program computes the same hash from the accounts and arguments. The program rejects a message for another program, another chain, another creator, or another coin address. A nonce can be used only once. An expired message is rejected.

The operator signs any valid canonical Solana mint address, and EVM addresses that end exactly in `7a6c`. A Solana `tagc` suffix is optional vanity. The Solana program does not compute base58 on chain. The EVM factory still checks itself that the CREATE2 result ends in `7a6c`.

The Solana operator key signs the cross-chain cooldown message and the launch authorization for the mint keypair. It must be a multisig or a hardware wallet, and be kept separate from any server host. Each EVM chain uses a different secp256k1 operator key, one EOA per chain, on a hardware wallet. It is not a hot key on the launch server host. The fee Safe is also one per chain, at least 2-of-3, and is not the operator. The operator key cannot withdraw the vault and cannot release liquidity. A leaked BSC key does not allow launches on Base. Rotation, revocation, the 48-hour delay, and `RenounceDisabled` exist on every factory. The 60-minute gap on the same chain is still checked by the program, so a second signature for the same name on the same chain still fails.

### EVM chains, EIP-712

The `TamtryFactory` verifies an EIP-712 digest, not the canonical Solana message and not `authorization_hash`. Domain: name `Tamtry Launchpad`, version string `"1"` (not the Solana message version byte), `chainId` is the chain of that factory (not always 4663), `verifyingContract` is the factory address on that chain. The hashed fields:

`Launch(address creator,address coin,address pairAsset,string name,string ticker,string uri,uint256 supply,uint256 pairDeposit,uint256 expiry,bytes32 nonce)`

`uri` enters the typehash as an EIP-712 string, that is `keccak256(bytes(uri))`. Two different URIs produce different digests. `salt` is not in the typehash. The server rejects a URI that fails `metadata_uri_allowed` before signing. The factory uses the same rule: prefix `https://` or `ipfs://` with a non-empty remainder, length 1 to 200, every byte from `0x21` to `0x7e`, and it rejects `@`, double quote, `<`, `>`, `\`, and backtick. The signed address is 20 bytes, not a left-padded 32-byte blob. `coin` is in the typehash, so a CREATE2 salt that changes the coin address changes the digest.

The signature is 65 bytes secp256k1 `(r || s || v)`, `v` only 27 or 28, and `s` in the range `1` to `n/2`. The server rejects zero `s`, high `s`, and `v` outside 27 or 28. This signer and the web client only accept a 65-byte secp256k1 EOA signature, `v` in `{27, 28}`, and low `s`. EIP-1271 is out of scope. There is no contract-wallet configuration mode, and no `eth_call` to read bytecode or verify a contract signature. The configured operator must be the same EOA as the operator in the factory. The factory rejects an account whose `code.length` is non-zero in the constructor, in the operator candidate check, and again in `applyOperator`, so a contract later installed at that address cannot be appointed. The factory operator is not the fee multisig and not the Ownable owner.

Routine rotation is `rotateOperator`. In one transaction it revokes the currently active operator, with the same effect as `revokeOperator` (`operator` becomes the zero address, a pending proposal is canceled, an `OperatorRevoked` event is emitted), then proposes a replacement and starts a new 48-hour clock. During that clock launches stop: `createCoin` fails with `NoOperator` before the signature check. `proposeOperator` does not let the old key stay alive. It only succeeds if `operator` is already the zero address. If an operator is still installed, the transaction reverts with `OperatorStillActive`. After `revokeOperator`, the sequence `proposeOperator`, 48 hours, and `applyOperator` still works. `revokeOperator` remains the way to stop launches without a replacement. `applyOperator` is unchanged: anyone may call it after the delay, the zero address and a contract cannot be installed, and after it takes effect signatures from the old key fail with `BadAuthorization`. `renounceOwnership` always reverts with `RenounceDisabled`. Ownership only moves through `transferOwnership` and `acceptOwnership`.

`revokeOperator` stops new launches only. Buys and sells on coins that already exist are stopped by `pause` and restored by `unpause`. The Ownable owner is the only caller. While `paused` is true, `createCoin` and every coin's `swap` revert `Paused`. A second pause reverts `AlreadyPaused`. `unpause` while trading is open reverts `NotPaused`. Peer transfers, holder and creator claims, `withdrawProtocol`, and `crankBuyback` stay available. `renouncePause` permanently disables `pause` and `unpause`, including for a later owner, and reverts `Paused` if trading is currently stopped so the freeze cannot be locked in. After that, those three calls revert `PauseRenounced`. The quote whitelist stays with the immutable fee multisig. Pause does not add a withdraw, rescue, or mint path.

The Ownable owner and the fee multisig should be a Safe, or an equivalent multisig, with a threshold of at least 2-of-3 and signers on hardware keys. Monitor `OperatorRevoked`, `OperatorProposed`, `OperatorProposalCanceled`, `OperatorApplied`, `TradingPaused`, `TradingUnpaused`, `PauseAuthorityRenounced`, and the ownership transfer events. The Ownable owner has no function to withdraw funds, rescue tokens, claim fees, or move coin and pair reserves. Checks in this repository: `TamtryFactory` has no `withdraw`, `rescue`, or claim. `setQuote` compares `msg.sender` with the `immutable` fee multisig, not with `owner()`. `TamtryCoin` is not Ownable. `feeMultisig` in the coin is filled from the factory's `immutable` multisig, and `withdrawProtocol` only accepts that `msg.sender`. Compromise of the owner Safe or the fee multisig cannot be fully removed in code.

A leaked operator key does not require a new factory. The owner calls `rotateOperator`, or `revokeOperator` then `proposeOperator`, so the old key dies immediately, and then waits 48 hours. A failed `ecrecover` also returns the zero address, so the factory reverts `createCoin` with `NoOperator` before `SignatureChecker` while the operator is empty. The server does not store the operator key.

The pair deposit is a uint256 on EVM chains. A value that does not fit in `u64` is valid there. Solana rejects a deposit that does not fit in `u64`. `minDeposit` and `pairDeposit` are raw token base units. The factory does not call `decimals()`. Ten Circle USDC (6 decimals) is `10000000`, not `10 ether`. Circle USDC on Base is 6 decimals. Binance-Peg BSC-USD and USDC are 18 decimals. The server and the web app store `decimals` per quote and do not swap those two numbers.

The factory rejects an authorization unless `block.timestamp < expiry` and `expiry <= block.timestamp + 900`. `MAX_AUTH_TTL` is 900 seconds, equal to `MAX_AUTH_TTL_SECS` in the server. `block.timestamp >= expiry` gives `AuthorizationExpired`. An `expiry` further than 900 seconds gives `AuthorizationTtl`. The comparison subtracts `block.timestamp` from `expiry` so that the addition `timestamp + 900` cannot wrap and widen the window. The server still issues an `expiry` ten minutes ahead (`SIGNATURE_TTL_SECS` 600) and rejects windows further than 900 seconds. The remote signer uses a 600-second window on its own clock. The web client also rejects an expiry outside 600 seconds. That is stricter than the factory limit, and it is not loosened beyond 900 seconds.

The factory `CHAIN_ID` is an `immutable` set by the constructor, not a constant 4663. The constructor reverts `WrongChain` if `chainId_` is zero or not equal to `block.chainid`. The bytecode does not hard-code 56, 97, 8453, 84532, or 4663. `createCoin` still reverts `WrongChain` if `block.chainid` does not equal that pin. The server allowlist is configuration: `4663` `robinhood`, `56` `bsc`, `97` `bsc-testnet`, `8453` `base`, `84532` `base-sepolia`. An id not in that list is rejected. Signing for one chain stays off until that chain's factory, numeric id, operator, quote list, and remote signer are filled in. A partial configuration is rejected when the process starts. The signer of one chain is never used for another chain, and never falls back to the Solana ed25519 key. One process rejects a mix of mainnet ids (`56`, `8453`, `4663`) with testnet ids (`97`, `84532`), and rejects two EVM chains that use the same operator. A factory with the same address on two chains is fine. The Robinhood login still uses the decimal id `4663`. The newer EVM chains use CAIP-2 `eip155:<id>` for the login Chain ID and for the commitment. One chain does not accept both spellings. A login for `eip155:56` does not allow launches on Base or Robinhood.

The `POST /v1/launch` response for an EVM chain contains `chain` as the API name (`bsc`, not `"56"`), `scheme` `eip712-secp256k1`, `signature_hex` of 130 hex characters, `digest_hex`, and an echo of the typed-data fields. The client rebuilds the digest from the fields the user entered, including the metadata URI, from the chosen chain id, and from the factory address of that chain. The client does not use a digest or chain id that is only echoed by the server. Then the client recovers the operator address for that chain.

An authorization nonce that has been sent to the signer must not be lost when the process restarts. If the HTTP response is lost, the same nonce must not be signed again. The server writes each authorization nonce, Solana and every EVM chain, to one append-only file of 32-byte records before asking for a signature. The config key is `issued_nonce_path` (`TAMTRY_ISSUED_NONCE_PATH` overrides it). An example is `data/issued-nonces.bin` in `server/config.example.json`. The file must already exist, be writable, and its size must be a multiple of 32 bytes with no duplicates. If signing is on and that path is missing, not writable, or cannot be loaded, the process refuses to start. The file is not placed in `keys/` and contains no secrets. The JSON store still drops expired nonces so the limit of one million does not get stuck. The append-only file is not dropped. An HTTP signer outside this process must keep the same nonce record in its own file and reject any nonce it has already issued. That is an interface requirement of the signer, not an option. A policy failure at the signer does not burn the nonce on the signer side. A timeout after the signer may already have signed still burns the nonce on this server, because the bytes were written before the call.

## Mint shape

### Solana

* An ed25519 keypair generated in the launcher. A `tagc` suffix is optional vanity, lower case when present.
* That keypair signs the creation transaction, then is discarded. There is no copy kept on any server.
* The supply is minted once into the pool in the same transaction.
* The mint authority, freeze authority, hook authority, and metadata authority are revoked in the same transaction.
* Decimals of a new coin: 6.
* Supply, in whole units: at least 1,000,000 and at most 1,000,000,000,000.

### EVM chains

* The factory is not upgradeable. The coin creation bytecode is fixed so that grinding CREATE2 salts stays valid.
* The coin address is computed from the factory address, the salt, and the bytecode hash. The salt is searched until the address ends in `7a6c`.
* The `7a6c` check is in the factory. A wrong salt reverts.
* Salt grinding happens at launch time, after the factory bytecode is frozen. There is no initial stock.
* The supply is minted once into the pool. There is no mint function afterwards.
* Decimals of a new coin: 18.
* The whole-unit supply limits are the same as Solana.
* One creator transaction creates the coin, the pool, and the deposit.

## Pool

Each coin has one constant-product pool inside the Tamtry program of that chain. A launch does not put liquidity in Raydium, Meteora, Uniswap, or anywhere else.

A third-party pool that someone else later creates with the same mint is outside the program. Swaps in that pool do not pay the Tamtry fee. The launchpad does not open a second pool, and cannot forbid anyone from opening one.

The initial price is the pair deposit divided by the supply. The creator deposits the entire pair side. The entire supply of the new coin goes into the pool. There is no token allocation for the creator outside the pool.

The minimum deposit per pair asset is set by the multisig before the first launch. An asset whose minimum has not been set cannot be used.

Solana uses WSOL for the SOL pair. Robinhood uses WETH for the ETH pair. Wrapping SOL into WSOL is an earlier creator transaction, not part of `create_coin`. The program does not accept gas lamports and does not wrap SOL itself. The deposit is drawn from the creator's existing token account.

The liquidity position is owned by the program. There is no instruction to withdraw liquidity, no instruction to burn the position, and no instruction to transfer ownership of the pool.

## Swap fee

Applies to buys and sells, on both chains.

* Buy: 3% of the pair asset paid by the user is taken first. 97% goes into the pool reserve. The coins out are computed from that 97%.
* Sell: the coins go into the pool, the gross pair asset is computed from the constant product, then 3% of that gross pair asset is taken. The user receives 97%.
* Integer rounding rounds the fee down. The remainder of the integer split 20/20/30/30 goes to the buyback-and-burn share, not to the launchpad vault. The four shares sum exactly to the fee that was taken. That is why the launchpad, dev, and holder shares never exceed 40% of the fee, at any amount. When the fee is not evenly divisible, the buyback share is larger than its 30% weight by that remainder. For a very small fee, that remainder can push the buyback share past 40% of that fee, because one unit cannot be split.
* Swaps are public. The website is not the only door. An aggregator that calls this pool pays the fee. An aggregator that swaps in another pool does not.

The constant-product formula uses the coin reserve and the pair reserve. `k` must not decrease. Slippage is guarded by the minimum amount the caller asks for. If the result is below the minimum, the transaction reverts.

## Holders

30% of the fee is the pair asset. This share is not sent to every wallet on every swap. Each swap raises the entitlement index in the pool.

Hold-time weight:

* Under 1 hour: 1×.
* From 1 hour to day 30: rises linearly from 1× to 2×.
* Day 30 and after: 2×.

The weight only changes the split inside the 30% pot. The weight does not mint extra fees. A claim must not make the holder pot negative.

The weight used is the weight at the last checkpoint, not a weight that grows silently every second. A checkpoint happens when the balance changes or at a claim. A holder who never interacts stays at the weight of their checkpoint. After a new checkpoint, the next swap uses the new weight. Swaps that are already past are not recomputed.

The hold clock:

* Starts when a balance goes from zero to non-zero.
* Adding to the balance first settles the entitlement already accrued, then moves the hold start to the balance-weighted average of the old start and now. Incoming coins bring zero hold time: `held_after = ceil(old_balance × held_before / new_balance)`, which is never more than `held_before`. The weight is then taken from `held_after`.
  * Dust barely moves the clock. A transfer of 1 atom (or 1 wei) to a holder of `B` atoms shortens their hold time by about `held / B`, which rounds to zero for any realistic balance, so third parties cannot grief a long-term holder back to 1×.
  * Aged dust cannot lift a large buy to 2×. Dust held for 30 days and then topped up 1000× ends up with about 1/1000 of the hold time, close to 1×.
  * The round-up favors the holder by at most one second per increase. It never exceeds the hold time the old coins already had.
* Reducing the balance does not reset the clock. The part that was sold is settled at the current checkpoint weight.
* A token transfer settles the sender's entitlement. The sender's clock is unchanged. The receiver's clock is averaged as above; the sender's hold time does not move with the coins.
* A zero balance clears the position.

On Solana, a holder record tracks exactly one token account: the owner's associated Token-2022 account for the coin. Coins in any other token account earn no holder share. A transfer between an owner's associated account and another account of the same owner changes only the associated side. A direct Token-2022 burn does not run the transfer hook, so the record can show more coins than the account holds. Every `swap`, `claim_holder`, and hook transfer first reconciles the record with the account balance, and anyone may call `sync_holder(owner)` to do it at any time. When a record is reconciled downward, the burned coins earn nothing since the last checkpoint (the burn time is unknown); that share is returned to the holder pot as unallocated quote and paid to the remaining holders with the next fee. The EVM coin has no holder-callable burn, so this case does not arise there.

On Solana, this transfer rule is installed through the Token-2022 transfer hook on the coin the program creates. The hook program is the separate `tamtry-hook` program. The hook authority, metadata authority, mint authority, and freeze authority do not exist after `create_coin`.

### Solana transfer hook (2026-12-08)

The holder books (holder records and the pool's holder fields) stay in `tamtry-solana`. `tamtry-hook` owns no books. The two programs meet at one instruction:

* A wallet transfer runs Token-2022 -> `tamtry-hook` `Execute` -> `tamtry-solana::hook_transfer`. The hook signs that call with its PDA `["hook-authority"]`. `hook_transfer` refuses any other signer.
* A `swap` runs `tamtry-solana` -> Token-2022 -> `tamtry-hook`. The swap has already written the books and marked the pool busy, so the hook returns without calling back. Nothing re-enters `tamtry-solana`.
* `Execute` proceeds only when Token-2022 has set the `transferring` flag on both token accounts, the mint names `tamtry-hook` as its hook, the validation account is the hook's PDA for the mint, and the pool is the Tamtry pool PDA for the mint. `hook_transfer` re-checks the token accounts, the flags, the mint's hook, and every PDA itself.
* `create_coin` has `tamtry-hook` write the mint's extra-account-metas list (`["extra-account-metas", mint]` under the hook program) through a CPI signed by the Tamtry config PDA. The hook refuses any other caller. The list is fixed and has six entries after the four standard accounts and the list itself: the Tamtry program id; the source owner's holder PDA and the destination owner's holder PDA (`["holder", mint, owner]` under Tamtry, owner read from bytes 32..64 of each token account; writable); the pool PDA (`["pool", mint]` under Tamtry; writable); the hook's `hook-authority` PDA; and the system program.
* `swap` passes the list, the hook program, the hook PDA, and the Tamtry program id so Token-2022 can resolve the list. On Robinhood Chain, the same rules are in the coin contract itself. A plain transfer that bypasses these rules must fail.

A claim pulls the pair asset to the caller's wallet, for the caller's entitlement only.

## Buyback then burn

30% of the fee accumulates as the pair asset in that coin's buyback vault.

The crank can be called by anyone. The crank buys the coin in the same pool, then burns that coin. The supply decreases. The crank does not take the 3% fee, so the buyback vault does not refill itself.

The caller sets the maximum amount of pair asset to spend and the minimum amount of coin that must be bought. If the price is worse than that limit, the transaction reverts. One crank may not spend more than the balance of that coin's vault.

One crank also spends at most 1% of the pool's pair-asset reserve, and a pool can be cranked at most once every 600 seconds. A crank is a predictable buy that anyone can trigger. Without these limits, one transaction could buy, crank the whole vault with no minimum, and sell, keeping most of the vault. A 1% crank moves the spot price by about 2%, which is less than the 3% + 3% fee of a round trip, so that sandwich loses money. The interval stops capped cranks from being chained inside one transaction or one block. Spreading the attack over several intervals means holding an open position for at least 10 minutes per step. This is a mitigation, not a proof: a patient trader can still position ahead of expected cranks, as with any public buyback.

## Vaults

* The 20% launchpad share accumulates as the pair asset in the program vault. It can only be withdrawn through the multisig. There is no hot key for withdrawal.
* The 20% dev share accumulates as the pair asset for the creator wallet recorded at launch. That wallet cannot be changed. The creator withdraws it themselves.
* No function changes the percentages after the program is installed.

## Solana instructions

The program only exposes these instructions.

| Instruction | Who | Result |
|---|---|---|
| `init` | multisig, co-signed by the program upgrade authority | Once. Stores the fee multisig, the authorization key, and an empty whitelist. The upgrade-authority check stops a third party from calling `init` first after deploy. |
| `set_quote` | multisig | Adds or disables a pair asset, plus its minimum deposit. Existing pools are unchanged. A Token-2022 pair asset is refused unless its only extensions are metadata (no transfer fee, hook, permanent delegate, default-frozen state, and so on). |
| `revoke_operator` | multisig | Stops new launches. Sets the operator to the zero key and clears any pending proposal. `create_coin` then fails with `NoOperator`. Buys and sells on existing pools keep working. |
| `rotate_operator` | multisig | Revokes the current operator in the same instruction and proposes a new one on a 48-hour clock. The candidate cannot be the zero key, the multisig, or the current operator. |
| `apply_operator` | anyone | After the 48 hours, installs the pending operator. |
| `pause` | multisig | Full emergency stop. `create_coin` and `swap` (buy and sell) fail with `Paused`. Claims, peer transfers, the buyback crank, and fee withdrawals stay open. A second call fails with `AlreadyPaused`. Fails with `PauseRenounced` after `renounce_pause`. |
| `unpause` | multisig | Restores launches, buys, and sells. Fails with `NotPaused` when trading is already open. |
| `renounce_pause` | multisig | Permanently disables `pause` and `unpause`. Fails with `Paused` while the protocol is paused, so the freeze cannot be locked in. Irreversible. |
| `create_coin` | creator and mint keypair | Checks the authorization, the 60-minute gap, and the whitelist. Creates the mint and the pool. Name, ticker, and URI go into the pool account. The deposit of the existing pair token is drawn from the creator's account, and the pool vault must then hold exactly the deposit. Fails with `Paused` while the protocol is paused, and with `NoOperator` while the operator is revoked. The mint, freeze, hook, and metadata authorities are revoked. The Token-2022 transfer hook and metadata are installed on the mint. |
| `swap` | anyone | Buy or sell. Takes 3% and splits it. Fails with `Paused` while the protocol is paused. The instruction reads the config account. |
| `claim_holder` | holder | Withdraws the holder's entitlement. |
| `claim_creator` | that coin's creator | Withdraws the 20% dev share. |
| `crank_buyback` | anyone | Buys then burns, with no fee. At most 1% of the pair reserve per crank, and one crank per 600 seconds. |
| `withdraw_protocol` | multisig | Withdraws the 20% launchpad share. |
| `sync_holder` | anyone | Reconciles one holder record with the owner's associated coin account (a closed account counts as zero). Removes the weight of coins burned outside the hook. |
| `hook_transfer` | the `tamtry-hook` program only (its `hook-authority` PDA signs) | Checkpoints the sender and the receiver for one Token-2022 transfer. Refused unless both token accounts are mid-transfer. |

The hook program `tamtry-hook` exposes `initialize_extra_account_metas` (only with the Tamtry config PDA as signer, so only from `create_coin`) and the Token-2022 `Execute` interface. It has no other instruction, no admin, and no pause flag. Pausing `create_coin` and `swap` on the main program covers every launch, buy, and sell. A wallet transfer still runs through the hook while trading is paused.

There is no instruction to withdraw liquidity, mint more, change the creator, change the percentages, or create a coin on another chain.

## EVM chain functions

The factory and the coin contract only expose functions equivalent to the Solana table. There is no DEX integration.

`createCoin` uses a CREATE2 salt and reverts if the coin address does not end in `7a6c`. If the pair asset is the wrapped native (`weth` in storage: WETH on Base and Robinhood, WBNB on BSC), the same transaction wraps `msg.value`. Any other pair token is pulled from the creator in the same transaction, and `msg.value` must be zero. Gas is not locked in the contract. The website uses the wallet and RPC estimates. The native token is BNB on BSC and ETH on Base and Robinhood.

`setQuote(asset, minDeposit, enabled)` is already the whitelist. Only the `immutable` fee multisig may call it. A later Ownable owner may not. Tokens can be added, their minimum changed, or disabled without a redeploy. Existing pools are unchanged. The call rejects the zero address, the factory, coins that were already created, addresses without code, and `enabled` with a zero `minDeposit`. `createCoin` rejects an inactive quote, a zero minimum, a token without code, and a `pairDeposit` below `minDeposit`. A balance-delta check rejects fee-on-transfer tokens. `minDeposit` is in raw base units, not an assumption of 18 decimals.

The whitelist, vaults, claims, and crank follow the same rules as Solana. The fee multisig changes the whitelist and the minimum deposits. The Ownable owner changes the operator and the pause flag, and can renounce pause authority. The factory bytecode and coin bytecode are not replaced. The Ownable owner does not withdraw funds. `setQuote` and `withdrawProtocol` stay with the immutable fee multisig. `renounceOwnership` always reverts. `pause`, `unpause`, and `renouncePause` are the EVM forms of the Solana pause instructions above. Every coin reads `factory.paused()` inside `swap`. The coin contract itself has no `pause` function.

## Whitelist

Matching uses the contract or mint address, not the symbol.

| Chain | What may be added |
|---|---|
| Solana | WSOL, USDC, and already-circulating stock-token mints, for example xStocks. |
| Robinhood Chain, 4663 | WETH, and Stock Tokens already circulating on chain 4663. Concrete addresses are still to be filled in by the multisig. |
| BNB Smart Chain, 56 | WBNB `0xbb4CdB9CBd36B01bD1cBaEBF2De08d9173bc095c` (18 decimals, wrapped native). BSC-USD `0x55d398326f99059fF775485246999027B3197955` (18 decimals, Binance-Peg, **not** official Tether USD₮). USDC `0x8AC76a51cc950d9822D68b83fE1Ad97B32Cd580d` (18 decimals, Binance-Peg, **not** Circle USDC). |
| Base, 8453 | WETH9 `0x4200000000000000000000000000000000000006` (18 decimals). Circle USDC `0x833589fCD6eDb6E08f4c7C32D4f71b54bdA02913` (**6 decimals**). |
| BSC testnet, 97 | WBNB `0xae13d989daC2f0dEbFf460aC112a837C89BAa7cd` (18 decimals). Code allowlist, not in the production env. |
| Base Sepolia, 84532 | Circle test USDC `0x036CbD53842c5426634e7929541eC2318f3dCF7e` (**6 decimals**). The WETH9 predeploy is the same as Base. Code allowlist, not in the production env. |

The addresses in the BSC and Base rows are the intended go-live list. The fee multisig calls `setQuote` after the factory is deployed. These addresses are not in the bytecode, not in a compiled whitelist in the server, and not bundled in the web app as defaults. Do not add USDbC `0xd9aAEc86B65D86f6A7B5B1b0c42FFA531710b6CA`. Robinhood addresses that have not been verified, and other assets outside this table, are filled in later by the multisig. Disabling one asset only stops new launches.

Ten Circle USDC is `10000000` base units, not `10 ether`. Do not assume Base USDC has 18 decimals, and do not assume Binance-Peg BSC-USD or USDC has 6 decimals.

A new coin is not a stock, even if the chosen pair is a stock token.

## Metadata

Name, ticker, and URI are stored in the pool account when the coin is created and cannot be changed. The Token-2022 metadata extension and the transfer hook are installed in the same transaction, and then cannot be changed. The image and description are behind that URI. The URI points at a file held by the launchpad service. The URI content does not change the 60-minute identity.

## What cannot be enforced inside one chain

* The 60-minute gap across chains. The program on the other chain cannot be seen. Enforcement is in the operator signer, plus the 60-minute gap on the same chain.
* Fees on a third-party pool that uses the same mint.
* A Solana vanity suffix inside the program. What the program checks is the address in the authorization message. The operator accepts any valid canonical Solana mint address.
* Registration in any third-party app.

## Out of scope for this specification

* One coin on two chains, twins, supply bridges, and one signature for two chains.
* A basket of several pair assets.
* A sniper tax in the first block.
* `createAccountWithSeed`.
* Changing the fee percentages.
* A creator token allocation outside the pool.

## Before mainnet

These tests must pass first, on both chains.

* There is no way to create two coins in one transaction.
* The same name on the same chain is rejected before 3600 seconds.
* An authorization message for another chain or program is rejected.
* A nonce cannot be used twice.
* An asset outside the whitelist is rejected.
* Buy and sell take 3% of the pair asset, and 97% follows the pool rule.
* The four fee shares sum exactly to the fee taken. The rounding remainder is in the buyback share. The launchpad, dev, and holder shares are not above 40% of the fee.
* A holder claim does not make the pot negative, including at 2× weight.
* Adding to a balance moves the hold start to the balance-weighted average, so dust barely moves it and aged dust plus a large buy stays near 1×. Moving tokens does not move the sender's hold clock to the receiver.
* A direct burn is reconciled: the record follows the coin account and the burned coins stop carrying weight.
* On Solana, buys and sells run end to end through Token-2022 and the transfer hook, and a direct or spoofed call to the hook or to `hook_transfer` changes nothing.
* The crank burns coins, reduces the supply, and takes no fee.
* Withdrawing liquidity and minting more both fail.
* The mint authority, freeze authority, hook authority, and metadata authority no longer exist after `create_coin`.
* On EVM chains, a salt that does not produce `7a6c` reverts.
* The fee-withdraw key cannot withdraw the dev, holder, or buyback shares.

An independent security audit is also required before any mainnet deployment.
