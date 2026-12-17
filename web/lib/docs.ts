export type DocBlock = { heading: string; body: string };

export const DOCS: { title: string; lede: string; blocks: DocBlock[] } = {
  title: "How Tamtry is locked",
  lede: "Plain language from the program spec. One launch makes one coin on one chain.",
  blocks: [
    {
      heading: "One coin, one chain",
      body: "You pick Solana or one EVM chain: Robinhood Chain, BNB Smart Chain, or Base. The same name on another chain is a different coin, with its own pool. A successful launch blocks that name and ticker on every chain for 60 minutes. A signature that never lands only holds the name for 10 minutes.",
    },
    {
      heading: "The fee is not a setting",
      body: "Every buy and sell pays 3% of the pair asset, inside the pool. 97% follows the constant product. Of the fee: 20% launchpad, 20% the creator wallet recorded at launch, 30% holders, 30% buyback then burn. Rounding dust goes to buyback. Launchpad, creator, and holders never take more than 40% of the fee.",
    },
    {
      heading: "Holders",
      body: "Under one hour the weight is 1×. It rises in a straight line to 2× at day 30. Adding to a balance settles what is already owed, then the clock moves to the balance-weighted average of the old start and now, so a small top-up barely moves it and dust sent by someone else cannot reset it. Selling does not reset the clock. A transfer does not carry the clock to the next wallet. On Solana the app calls open_holder before a first buy so the recipient has a record.",
    },
    {
      heading: "What a launch fixes",
      body: "By design (spec), not yet deployed. When a launch is live, the whole supply is minted once into the pool. There is no further mint, and liquidity is not withdrawn. Solana coins use 6 decimals and a mint that ends in tagc. EVM coins use 18 decimals and a CREATE2 address that ends in 7a6c. The pair asset uses the decimals in that chain's config: Circle USDC on Base is 6, and BNB-peg quotes are 18. The pair has to be on that chain's whitelist. The visual suffix is a brand. The factory address is the thing that cannot be faked.",
    },
    {
      heading: "Mainnet",
      body: "This site is an Experimental / Unaudited Beta. Tamtry has not had an independent security audit. Do not use real funds. Mainnet is not live. When the program, factory, RPC, and launch server are unset, this site stays in a coming-soon state and will not ask a wallet to sign.",
    },
  ],
};
