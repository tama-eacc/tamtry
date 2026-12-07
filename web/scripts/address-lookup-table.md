# Solana address lookup table for create_coin

`create_coin` is a versioned transaction. Static accounts are loaded from an address lookup table so the packet stays under Solana's 1232-byte limit, with 32 bytes of margin.

The table holds only addresses that do not change per launch:

- System program, Token program, Token-2022, associated-token program
- ed25519 precompile, compute budget program, instructions sysvar
- the config PDA (`["config"]`)
- the WSOL mint and its quote-entry PDA (`["quote", WSOL]`)

The Tamtry program id is not in the table. Those 32 bytes stay in the signed message. Signers (the creator and the one-time mint) cannot be loaded from a lookup table. Per-launch accounts (mint, pool, vaults, cooldown, nonce, the creator's token account) stay in the message too.

`@solana/web3.js` 1.99 also refuses to load an invoked program id from a lookup table. System, Token, Token-2022, the associated-token program, ed25519, and the compute budget stay in the signed message with this client. The table still lists them. The accounts the client does load from the table are the instructions sysvar, the config PDA, the WSOL mint, and the WSOL quote entry.

Addresses in a lookup table cannot be changed after they are appended. Deactivating the table makes new create transactions fail until a new table address is configured.

Create the table with a multisig or a hardware wallet as the authority. Extend it, check that every address below is present, then freeze it. Freeze removes the authority, so nothing can append another address afterward. Do not freeze before the extend has landed. Until it is frozen, the authority key can still extend the table, which is why that key should not be a hot key on the launch server.

## Print the addresses

From `web/`:

```bash
node scripts/print-address-lookup-table.mjs <PROGRAM_ID>
```

The script prints the addresses and these commands. It does not connect to a cluster, does not sign, and does not send. Do not pass it a key file.

```text
solana address-lookup-table create --authority <MULTISIG_OR_HARDWARE>
solana address-lookup-table extend <TABLE> --addresses <printed addresses>
solana address-lookup-table freeze <TABLE>
```

`create_coin` accepts exactly one ed25519 instruction in the transaction. Another instruction that also needs the ed25519 precompile cannot share that transaction. Send it separately.

Creating the table is an operator step. This repository does not do it. After the table exists, set `NEXT_PUBLIC_SOLANA_ADDRESS_LOOKUP_TABLE` to its address and rebuild the site. Until that value is set, the launch page does not ask a wallet to sign `create_coin`.

## WSOL

Wrapping SOL is a separate transaction that only credits the creator's own WSOL account. `create_coin` then pulls the deposit from that account. If create does not land, the creator closes the WSOL account and the lamports return to the same wallet. The close instruction's destination is the owner. The program never accepts lamports and never wraps SOL itself.
