"use client";

import { useWallet } from "@solana/wallet-adapter-react";
import { Connection, PublicKey } from "@solana/web3.js";
import { useEffect, useState } from "react";
import { usePathname } from "next/navigation";
import { useConnection } from "wagmi";
import { createPublicClient, http, isAddress, type Address } from "viem";
import { ArtFrame, Bolt, Shards } from "@/components/art";
import { LatticeMark } from "@/components/logo";
import { SummaryDialog, type SummaryRow } from "@/components/dialog";
import { useConnectModal } from "@/components/providers";
import { parseAddress } from "@/lib/address";
import { coinRoute, demoCoins } from "@/lib/indexer";
import { displayText } from "@/lib/media";
import { holdWeightBps, unclaimed, weightLabel } from "@/lib/fees";
import { formatUnits, parseUnits, SOLANA_COIN_DECIMALS, type EvmChainId } from "@/lib/normalize";
import { buildClaimCreatorTx, buildClaimHolderTx, buildCrankTx, buildSwapTx } from "@/lib/solana/build";
import { decodeHolder, decodePool } from "@/lib/solana/decode";
import { findPda } from "@/lib/solana/instructions";
import { coinAbi, erc20Abi, factoryAbi } from "@/lib/evm/calls";
import { assertClientDeadline, assertFactoryRegistry, DESIGN_GUARANTEE, prepareSwapQuote, quoteForMint } from "@/lib/guards";
import { readyEvmChains, type PublicConfig, type QuoteAsset } from "@/lib/config";

type PoolView = {
  name: string;
  ticker: string;
  creator: string;
  quote: string;
  quoteDecimals: number;
  coinDecimals: number;
  tokenProgram: "spl" | "token2022";
  wrapNative: boolean;
  coinReserve: bigint;
  quoteReserve: bigint;
  buyback: bigint;
  creatorOwed: bigint;
  holderIndex: bigint;
  holdBps: number;
  claimable: bigint | null;
  source: "chain" | "demo" | "empty";
};

export function CoinPage() {
  const { config, openConnect } = useConnectModal();
  const solana = useWallet();
  const eth = useConnection();
  const route = coinRoute(usePathname());
  const address = route?.address ?? "";
  const routeChain = route?.chain ?? null;
  const [side, setSide] = useState<"buy" | "sell">("buy");
  const [amount, setAmount] = useState("");
  const [slippage, setSlippage] = useState("1");
  const [deadlineMin, setDeadlineMin] = useState("2");
  const [confirmSlip, setConfirmSlip] = useState(false);
  const [pool, setPool] = useState<PoolView | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const [prompt, setPrompt] = useState<{ title: string; rows: SummaryRow[]; body: string } | null>(null);

  useEffect(() => {
    let cancel = false;
    void loadPool(address, routeChain, config, solana.publicKey?.toBase58() ?? null, eth.address ?? null)
      .then((next) => { if (!cancel) setPool(next); })
      .catch(() => { if (!cancel) setPool(emptyPool()); });
    return () => { cancel = true; };
  }, [address, routeChain, config, solana.publicKey, eth.address]);

  const amountIn = pool ? parseUnits(amount, side === "buy" ? pool.quoteDecimals : pool.coinDecimals) : null;
  let floor: bigint | null = null;
  let slipNote: string | null = null;
  if (pool && pool.source === "chain" && amountIn && amountIn > 0n) {
    try {
      floor = prepareSwapQuote({
        side,
        coinReserve: pool.coinReserve,
        quoteReserve: pool.quoteReserve,
        amountIn,
        slippagePercent: slippage,
        confirmedHigh: confirmSlip,
      });
    } catch (err) {
      slipNote = err instanceof Error ? err.message : "Slippage was rejected.";
    }
  } else if (pool && amountIn === null && amount.trim() !== "") {
    slipNote = "Amount is not a valid size for this pair.";
  }
  const weight = pool ? weightLabel(pool.holdBps) : "1×";
  const progress = pool ? Math.min(100, ((pool.holdBps - 10_000) / 100)) : 0;

  async function previewAction(kind: "swap" | "claim" | "creator" | "crank") {
    setError(null);
    if (!pool || pool.source === "empty") {
      setError("There is no pool to trade. Mainnet is not live.");
      return;
    }
    if (pool.source === "demo") {
      setError("This is labeled DEMO data. It cannot be signed.");
      return;
    }
    const rows: SummaryRow[] = [
      ["Coin", address],
      ["Side", kind],
      ["Minimum out", floor?.toString() ?? "—"],
      ["Deadline", `${deadlineMin} min`],
      ["Fee", "3% of the pair asset"],
    ];
    if (!config.solanaProgram && !Object.values(config.evm).some((row) => row.factory)) {
      setPrompt({ title: "Coming soon", rows, body: "Program and factory addresses are unset, so this page will not build a transaction." });
      return;
    }
    try {
      if (parseAddress("solana", address) && config.solanaProgram && config.solanaRpc && solana.publicKey) {
        const started = Date.now();
        if (kind === "swap" || kind === "crank") assertClientDeadline(deadlineMin, started);
        const fresh = await readSolanaReserves(config.solanaRpc, config.solanaProgram, address);
        const listed = quoteForMint(fresh.quoteMint, config.solanaQuotes);
        const needsAmount = kind === "swap" || kind === "crank";
        const parsedAmount = needsAmount
          ? parseUnits(amount, kind === "swap" && side === "sell" ? pool.coinDecimals : listed.decimals)
          : 1n;
        if (needsAmount && !parsedAmount) throw new Error("Amount is not a valid size for this pair.");
        const freshAmount = parsedAmount ?? 1n;
        const freshMin = kind === "swap"
          ? prepareSwapQuote({
              side,
              coinReserve: fresh.coinReserve,
              quoteReserve: fresh.quoteReserve,
              amountIn: freshAmount,
              slippagePercent: slippage,
              confirmedHigh: confirmSlip,
            })
          : 1n;
        const built = kind === "swap"
          ? buildSwapTx({
              configuredProgram: config.solanaProgram,
              tamtryProgram: config.solanaProgram,
              hookProgram: config.solanaHookProgram,
              user: solana.publicKey.toBase58(),
              mint: address,
              quoteMint: listed.address,
              quoteTokenProgram: listed.tokenProgram,
              wrapNative: listed.wrapNative,
              side,
              amountIn: freshAmount,
              minOut: freshMin,
              holderExists: pool.claimable !== null,
            })
          : kind === "claim"
            ? buildClaimHolderTx({ configuredProgram: config.solanaProgram, tamtryProgram: config.solanaProgram, user: solana.publicKey.toBase58(), mint: address, quoteMint: listed.address, quoteTokenProgram: listed.tokenProgram })
            : kind === "creator"
              ? buildClaimCreatorTx({ configuredProgram: config.solanaProgram, tamtryProgram: config.solanaProgram, creator: solana.publicKey.toBase58(), mint: address, quoteMint: listed.address, quoteTokenProgram: listed.tokenProgram })
              : buildCrankTx({
                  configuredProgram: config.solanaProgram,
                  tamtryProgram: config.solanaProgram,
                  cranker: solana.publicKey.toBase58(),
                  mint: address,
                  quoteMint: listed.address,
                  quoteTokenProgram: listed.tokenProgram,
                  maxIn: freshAmount,
                  minOut: freshMin,
                });
        if (built.transaction.instructions.some((ix) => ix.programId.toBase58() !== config.solanaProgram && !allowed(ix.programId.toBase58()))) {
          throw new Error("Instruction program is not allowlisted.");
        }
        const connection = new Connection(config.solanaRpc, "confirmed");
        const target = built.versioned;
        let simulation = built.fits ? "Simulating…" : `Packet is ${built.bytes} bytes and does not fit. Signing stays closed.`;
        if (built.fits && target) {
          const result = await connection.simulateTransaction(target, { sigVerify: false, replaceRecentBlockhash: true });
          simulation = result.value.err ? `Simulation failed: ${JSON.stringify(result.value.err)}` : "Simulation succeeded. The wallet is not open yet.";
        } else if (built.fits) {
          built.transaction.recentBlockhash = (await connection.getLatestBlockhash()).blockhash;
          const result = await connection.simulateTransaction(built.transaction);
          simulation = result.value.err ? `Simulation failed: ${JSON.stringify(result.value.err)}` : "Simulation succeeded. The wallet is not open yet.";
        }
        const failed = simulation.startsWith("Simulation failed") || simulation.includes("does not fit");
        setPrompt({
          title: failed ? "Not signed" : "Review the swap",
          rows: [...rows, ["Minimum out", freshMin.toString()], ...built.summary.map((line, i) => [`Step ${i + 1}`, line] as SummaryRow)],
          body: simulation,
        });
        if (!failed && solana.signTransaction && kind === "swap") {
          assertClientDeadline(deadlineMin, started);
          setNote("Simulation succeeded. The deadline is checked again before the wallet opens.");
        }
        return;
      }
      setPrompt({ title: "Connect a wallet", rows, body: "The coin page will not invent a signature. Connect the wallet that should receive the coins." });
      openConnect();
    } catch (err) {
      setError(err instanceof Error ? err.message : "Could not build the transaction.");
    }
  }

  return (
    <div className="page">
      <div className="page-word" aria-hidden="true">{displayText(pool?.ticker || "COIN", 10)}</div>
      <aside className="folio">
        <div>No.<br />001</div>
        <div className="rule" />
        <div>SOL<br />EVM</div>
        <div className="rule" />
        <div>3% fee<br />→ 30% holders</div>
        <div className="crosshair" aria-hidden="true" />
        <LatticeMark className="rail-mark" size={36} />
        <p className="rail-tag">Tamtry · SOL / EVM · Building</p>
      </aside>
      <div className="coin-layout">
        <div className="hero-art coin-art">
          <Shards />
          <ArtFrame id="coin" />
        </div>
        <div className="coin-center">
          <p className="kicker">{pool?.source === "demo" ? "DEMO — not a market" : pool?.source === "chain" ? "On chain" : "No pool yet"}</p>
          <Bolt />
          <h1 className="neon">${displayText(pool?.ticker || "COIN", 10)}</h1>
          <p className="fine">{pool?.source === "chain" ? "Spot from reserves. The line is empty until trades are indexed." : "No trades yet."}</p>
          <div className="torn-row">
            <article className="scrap">
              <span>Your hold weight</span>
              <strong>{weight}</strong>
              <div className="meter" aria-hidden="true"><i style={{ left: `${progress}%` }} /></div>
              <span>1× → 2×</span>
            </article>
            <article className="scrap">
              <span>Claimable rewards</span>
              <strong>{pool?.claimable !== null && pool?.claimable !== undefined ? formatUnits(pool.claimable, pool.quoteDecimals, 4) : "—"}</strong>
              <button type="button" onClick={() => void previewAction("claim")}>Claim</button>
            </article>
            <article className="scrap">
              <span>Buyback & burn chest</span>
              <strong>{pool && pool.source !== "empty" ? formatUnits(pool.buyback, pool.quoteDecimals, 4) : "—"}</strong>
              <button type="button" onClick={() => void previewAction("crank")}>Crank</button>
            </article>
          </div>
          <p className="fine guarantee">{DESIGN_GUARANTEE}. A live launch revokes the mint and leaves liquidity in the pool.</p>
          {pool && eth.address && pool.creator.toLowerCase() === eth.address.toLowerCase() ? (
            <button type="button" className="ghost" onClick={() => void previewAction("creator")}>Creator claim</button>
          ) : null}
          {pool && solana.publicKey && pool.creator === solana.publicKey.toBase58() ? (
            <button type="button" className="ghost" onClick={() => void previewAction("creator")}>Creator claim</button>
          ) : null}
        </div>
        <form className="glass swap-card" onSubmit={(event) => { event.preventDefault(); void previewAction("swap"); }}>
          <div className="switch">
            <h2 className="serif-line" style={{ fontSize: "2.6rem", margin: 0 }}>Buy / Sell</h2>
            <button type="button" className="ghost" onClick={() => setSide(side === "buy" ? "sell" : "buy")}>{side}</button>
          </div>
          <label className="field"><span>Amount</span><input value={amount} inputMode="decimal" onChange={(event) => setAmount(event.target.value)} /></label>
          <p className="fine">3% fee · min out {floor?.toString() ?? "—"}</p>
          {slipNote ? <p className="error">{slipNote}</p> : null}
          <label className="field"><span>Slippage %</span><input value={slippage} onChange={(event) => setSlippage(event.target.value)} /></label>
          {Number(slippage) > 1 ? (
            <label className="fine confirm-slip">
              <input type="checkbox" checked={confirmSlip} onChange={(event) => setConfirmSlip(event.target.checked)} />
              I confirm slippage above 1%. The cap is 5%.
            </label>
          ) : null}
          <label className="field"><span>Deadline minutes</span><input value={deadlineMin} onChange={(event) => setDeadlineMin(event.target.value)} /></label>
          <p className="fine">The wallet opens only if this minute has not passed since you asked to swap.</p>
          {error ? <p className="error" role="alert">{error}</p> : null}
          {note ? <p className="fine">{note}</p> : null}
          <button className="magenta" type="submit" style={{ width: "100%" }}>Swap →</button>
        </form>
      </div>
      {prompt ? <SummaryDialog title={prompt.title} rows={prompt.rows} body={prompt.body} onClose={() => setPrompt(null)} /> : null}
    </div>
  );
}

function emptyPool(): PoolView {
  return {
    name: "", ticker: "", creator: "", quote: "", quoteDecimals: 0, coinDecimals: 0, tokenProgram: "spl", wrapNative: false,
    coinReserve: 0n, quoteReserve: 0n, buyback: 0n, creatorOwed: 0n, holderIndex: 0n,
    holdBps: 10_000, claimable: null, source: "empty",
  };
}

function evmReadTarget(address: string, routeChain: EvmChainId | null, config: PublicConfig): { factory: string; rpc: string; quotes: QuoteAsset[] } | null {
  if (!isAddress(address)) return null;
  if (routeChain) {
    const row = config.evm[routeChain];
    if (!row.factory || !row.rpc) return null;
    return { factory: row.factory, rpc: row.rpc, quotes: row.quotes };
  }
  const ready = readyEvmChains(config);
  if (ready.length !== 1 || !ready[0]?.factory || !ready[0].rpc) return null;
  return { factory: ready[0].factory, rpc: ready[0].rpc, quotes: ready[0].quotes };
}

function allowed(program: string): boolean {
  return [
    "11111111111111111111111111111111",
    "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
    "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb",
    "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL",
    "ComputeBudget111111111111111111111111111111",
    "Ed25519SigVerify111111111111111111111111111",
  ].includes(program);
}

async function readSolanaReserves(rpc: string, program: string, mintAddress: string) {
  const connection = new Connection(rpc, "confirmed");
  const programKey = new PublicKey(program);
  const mint = new PublicKey(mintAddress);
  const poolKey = findPda(programKey, [Buffer.from("pool"), mint.toBuffer()]);
  const info = await connection.getAccountInfo(poolKey);
  if (!info || info.owner.toBase58() !== program) throw new Error("Pool account is not owned by the configured program.");
  const decoded = decodePool(info.data);
  if (!decoded || decoded.mint !== mintAddress) throw new Error("Pool data does not match this mint.");
  return decoded;
}

async function loadPool(
  address: string,
  routeChain: EvmChainId | null,
  config: PublicConfig,
  solanaWallet: string | null,
  ethWallet: string | null,
): Promise<PoolView> {
  const program = config.solanaProgram;
  const solanaRpc = config.solanaRpc;
  const solanaQuotes = config.solanaQuotes;
  const demo = config.demo;
  const demoHit = demoCoins(demo).find((coin) => coin.address === address);
  if (demoHit) {
    return {
      name: demoHit.name,
      ticker: demoHit.ticker,
      creator: "",
      quote: "",
      quoteDecimals: 0,
      coinDecimals: 0,
      tokenProgram: "spl",
      wrapNative: false,
      coinReserve: 0n,
      quoteReserve: 0n,
      buyback: 0n,
      creatorOwed: 0n,
      holderIndex: 0n,
      holdBps: 10_000,
      claimable: null,
      source: "demo",
    };
  }
  if (routeChain === null && program && solanaRpc && parseAddress("solana", address)) {
    const connection = new Connection(solanaRpc, "confirmed");
    const programKey = new PublicKey(program);
    const mint = new PublicKey(address);
    const poolKey = findPda(programKey, [Buffer.from("pool"), mint.toBuffer()]);
    const info = await connection.getAccountInfo(poolKey);
    if (!info || info.owner.toBase58() !== program) return emptyPool();
    const decoded = decodePool(info.data);
    if (!decoded || decoded.mint !== address) return emptyPool();
    let listed: QuoteAsset;
    try {
      listed = quoteForMint(decoded.quoteMint, solanaQuotes);
    } catch {
      return emptyPool();
    }
    let holdBps = 10_000;
    let claimable: bigint | null = null;
    if (solanaWallet) {
      const holderKey = findPda(programKey, [Buffer.from("holder"), mint.toBuffer(), new PublicKey(solanaWallet).toBuffer()]);
      const holderInfo = await connection.getAccountInfo(holderKey);
      if (holderInfo && holderInfo.owner.toBase58() === program) {
        const holder = decodeHolder(holderInfo.data);
        if (holder) {
          const held = holder.holdSince > 0n ? Number(BigInt(Math.floor(Date.now() / 1000)) - holder.holdSince) : 0;
          holdBps = holdWeightBps(held);
          claimable = unclaimed({
            balance: holder.balance,
            weightBps: holder.weightBps,
            indexPaid: holder.indexPaid,
            pending: holder.pending,
          }, decoded.holderIndex);
        }
      }
    }
    return {
      name: decoded.name,
      ticker: decoded.ticker,
      creator: decoded.creator,
      quote: listed.address,
      quoteDecimals: listed.decimals,
      coinDecimals: SOLANA_COIN_DECIMALS,
      tokenProgram: listed.tokenProgram,
      wrapNative: listed.wrapNative,
      coinReserve: decoded.coinReserve,
      quoteReserve: decoded.quoteReserve,
      buyback: decoded.buybackOwed,
      creatorOwed: decoded.creatorOwed,
      holderIndex: decoded.holderIndex,
      holdBps,
      claimable,
      source: "chain",
    };
  }
  const target = evmReadTarget(address, routeChain, config);
  if (target?.factory && target.rpc) {
    const factory = target.factory;
    const client = createPublicClient({ transport: http(target.rpc) });
    const coin = address as Address;
    const registered = await client.readContract({ address: factory as Address, abi: factoryAbi, functionName: "isCoin", args: [coin] });
    try {
      assertFactoryRegistry(registered);
    } catch {
      return emptyPool();
    }
    const [name, symbol, creator, quoteAsset, coinReserve, quoteReserve, buyback, creatorOwed, holderIndex] = await Promise.all([
      client.readContract({ address: coin, abi: coinAbi, functionName: "name" }),
      client.readContract({ address: coin, abi: coinAbi, functionName: "symbol" }),
      client.readContract({ address: coin, abi: coinAbi, functionName: "creator" }),
      client.readContract({ address: coin, abi: coinAbi, functionName: "quoteAsset" }),
      client.readContract({ address: coin, abi: coinAbi, functionName: "coinReserve" }),
      client.readContract({ address: coin, abi: coinAbi, functionName: "quoteReserve" }),
      client.readContract({ address: coin, abi: coinAbi, functionName: "buybackOwed" }),
      client.readContract({ address: coin, abi: coinAbi, functionName: "creatorOwed" }),
      client.readContract({ address: coin, abi: coinAbi, functionName: "holderIndex" }),
    ]);
    let listed: QuoteAsset;
    try {
      listed = quoteForMint(quoteAsset, target.quotes);
    } catch {
      return emptyPool();
    }
    const quoteDecimals = await client.readContract({ address: listed.address as Address, abi: erc20Abi, functionName: "decimals" });
    const coinDecimals = await client.readContract({ address: coin, abi: erc20Abi, functionName: "decimals" });
    let holdBps = 10_000;
    let claimable: bigint | null = null;
    if (ethWallet && isAddress(ethWallet)) {
      const holder = await client.readContract({ address: coin, abi: coinAbi, functionName: "holders", args: [ethWallet] });
      const held = holder[4] > 0n ? Number(BigInt(Math.floor(Date.now() / 1000)) - holder[4]) : 0;
      holdBps = Number(holder[3]) || holdWeightBps(held);
      claimable = unclaimed({ balance: holder[0], weightBps: holder[3], indexPaid: holder[2], pending: holder[1] }, holderIndex);
    }
    return {
      name, ticker: symbol, creator, quote: listed.address, quoteDecimals: Number(quoteDecimals), coinDecimals: Number(coinDecimals), tokenProgram: "spl", wrapNative: listed.wrapNative,
      coinReserve, quoteReserve, buyback, creatorOwed, holderIndex, holdBps, claimable, source: "chain",
    };
  }
  return emptyPool();
}
