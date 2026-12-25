"use client";

import { useWallet } from "@solana/wallet-adapter-react";
import { Connection, PublicKey, Transaction, VersionedTransaction } from "@solana/web3.js";
import { useEffect, useRef, useState } from "react";
import { useConnection, useSignMessage, useSwitchChain, useWriteContract } from "wagmi";
import { createPublicClient, http, isAddress, type Address, type Hex } from "viem";
import { Portrait } from "@/components/art";
import { ImageCropDialog } from "@/components/image-crop";
import { SummaryDialog, type SummaryRow } from "@/components/dialog";
import { useConnectModal } from "@/components/providers";
import { parseAddress } from "@/lib/address";
import { parseAuthorization, validateAuthorization, validateChallenge, type LaunchFields } from "@/lib/auth";
import { bytesToHex, hexToBytes } from "@/lib/bytes";
import { advertisedEvmChains, chainReady, type QuoteAsset } from "@/lib/config";
import { postJson } from "@/lib/http";
import { canonicalMessage, chainAuthId } from "@/lib/message";
import { imageOk } from "@/lib/media";
import {
  identityIsStoredForm,
  isEvmChain,
  metadataUri,
  nativeSymbol,
  normalizeName,
  normalizeTicker,
  parseUnits,
  wholeSupply,
  type ChainId,
  type EvmChainId,
} from "@/lib/normalize";
import { exactPairApprove, quoteForMint } from "@/lib/guards";
import { addressForSeed, grindTagcCandidate, isTagcAddress } from "@/lib/tagc";
import {
  assertLookupCovers,
  buildCreateCoinTx,
  buildWsolCloseTx,
  buildWsolWrapTx,
  compileVersioned,
  partialSignMint,
  wsolShortfall,
} from "@/lib/solana/build";
import { associatedTokenAddress, quoteTokenProgram, splTokenAmount, TOKEN_PROGRAM, wsolAccountProblem, WSOL_MINT } from "@/lib/solana/instructions";
import {
  createCoinCall,
  erc20Abi,
  factoryAbi,
  grindSalt,
  initCodeHash,
  type LaunchTuple,
} from "@/lib/evm/calls";

type Prompt = {
  title: string;
  rows: SummaryRow[];
  body?: string;
  confirmLabel?: string;
  onConfirm?: () => void;
  onClose?: () => void;
};

export function LaunchPage() {
  const { config, openConnect } = useConnectModal();
  const solana = useWallet();
  const eth = useConnection();
  const { signMessageAsync } = useSignMessage();
  const { switchChainAsync } = useSwitchChain();
  const { writeContractAsync } = useWriteContract();
  const [chain, setChain] = useState<ChainId>("solana");
  const [step, setStep] = useState(0);
  const [name, setName] = useState("");
  const [ticker, setTicker] = useState("");
  const [uri, setUri] = useState("");
  const [supply, setSupply] = useState("1000000000");
  const [deposit, setDeposit] = useState("");
  const [quoteIndex, setQuoteIndex] = useState(0);
  const [preview, setPreview] = useState<string | null>(null);
  const [cropSrc, setCropSrc] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [expiry, setExpiry] = useState<number | null>(null);
  const [now, setNow] = useState(() => Math.floor(Date.now() / 1000));
  const [result, setResult] = useState<string | null>(null);
  const [recoverWsol, setRecoverWsol] = useState(false);
  const [busy, setBusy] = useState(false);
  const [prompt, setPrompt] = useState<Prompt | null>(null);
  const [mintAddress, setMintAddress] = useState<string | null>(null);
  const [grindTried, setGrindTried] = useState(0);
  const [grindOn, setGrindOn] = useState(false);
  const [grindEpoch, setGrindEpoch] = useState(0);
  const mintRef = useRef<{ address: string; seed: Uint8Array } | null>(null);
  const evmChain = isEvmChain(chain) ? config.evm[chain] : null;
  const quotes = chain === "solana" ? config.solanaQuotes : (evmChain?.quotes ?? []);
  const chainChoices = advertisedEvmChains(config);
  const quote = quotes[quoteIndex] ?? null;
  const storedName = normalizeName(name);
  const storedTicker = normalizeTicker(ticker);
  const live = chainReady(config, chain);

  useEffect(() => {
    const id = window.setInterval(() => setNow(Math.floor(Date.now() / 1000)), 1000);
    return () => window.clearInterval(id);
  }, []);

  useEffect(() => {
    return () => {
      const held = mintRef.current;
      if (!held) return;
      held.seed.fill(0);
      mintRef.current = null;
    };
  }, []);

  useEffect(() => {
    if (chain !== "solana" || mintRef.current) return;
    let cancelled = false;
    queueMicrotask(() => {
      if (cancelled || mintRef.current) return;
      const minted = localMint();
      if (!minted) return;
      mintRef.current = minted;
      setMintAddress(minted.address);
    });
    return () => {
      cancelled = true;
    };
  }, [chain, grindEpoch]);

  useEffect(() => {
    if (chain !== "solana" || !grindOn) return;
    if (mintRef.current && isTagcAddress(mintRef.current.address)) return;
    const worker = new Worker(new URL("../workers/tagc.worker.ts", import.meta.url));
    let stopped = false;
    worker.onmessage = (event: MessageEvent<{ type?: string; tried?: number; address?: string; seed?: Uint8Array }>) => {
      const data = event.data;
      if (stopped || !data || typeof data.type !== "string") return;
      if (data.type === "progress" && typeof data.tried === "number") {
        setGrindTried(data.tried);
        return;
      }
      if (data.type !== "found" || !(data.seed instanceof Uint8Array)) return;
      const seed = data.seed;
      let address = "";
      try {
        address = addressForSeed(seed);
      } catch {
        seed.fill(0);
        return;
      }
      if (!isTagcAddress(address) || (data.address && data.address !== address)) {
        seed.fill(0);
        return;
      }
      const previous = mintRef.current;
      mintRef.current = { address, seed };
      if (previous) previous.seed.fill(0);
      setMintAddress(address);
      setGrindOn(false);
      if (typeof data.tried === "number") setGrindTried(data.tried);
      stopped = true;
      worker.terminate();
    };
    return () => {
      stopped = true;
      worker.postMessage("stop");
      worker.terminate();
    };
  }, [chain, grindOn, grindEpoch]);

  const countdown = expiry ? Math.max(0, expiry - now) : null;
  const mintIsTagc = mintAddress ? isTagcAddress(mintAddress) : false;

  function holdMint(next: { address: string; seed: Uint8Array }) {
    const previous = mintRef.current;
    mintRef.current = next;
    if (previous) previous.seed.fill(0);
    setMintAddress(next.address);
  }

  function replaceWithRandomMint() {
    setGrindOn(false);
    const minted = localMint();
    if (!minted) return;
    holdMint(minted);
    setGrindTried(0);
  }

  function clearCropSource() {
    if (cropSrc && cropSrc !== preview) URL.revokeObjectURL(cropSrc);
    setCropSrc(null);
  }

  function onFile(file: File | null) {
    if (!file) return;
    const reader = new FileReader();
    reader.onload = () => {
      const bytes = new Uint8Array(reader.result as ArrayBuffer);
      if (!imageOk(bytes, file.type)) {
        setError("Use a PNG, JPEG, WEBP, or GIF under 2 MB. SVG is rejected.");
        return;
      }
      setError(null);
      if (cropSrc && cropSrc !== preview) URL.revokeObjectURL(cropSrc);
      setCropSrc(URL.createObjectURL(file));
    };
    reader.readAsArrayBuffer(file);
  }

  function applyCrop(_file: File, previewUrl: string) {
    if (preview && preview !== previewUrl) URL.revokeObjectURL(preview);
    if (cropSrc && cropSrc !== preview && cropSrc !== previewUrl) URL.revokeObjectURL(cropSrc);
    setPreview(previewUrl);
    setCropSrc(null);
  }

  async function closeWrappedSol() {
    const signSolanaTransaction = solana.signTransaction;
    if (!solana.publicKey || !signSolanaTransaction || !config.solanaRpc || !config.solanaProgram) return;
    const built = buildWsolCloseTx({ tamtryProgram: config.solanaProgram, owner: solana.publicKey.toBase58() });
    const rpc = config.solanaRpc;
    setPrompt({
      title: "Close the WSOL account",
      rows: [
        ["Account", "Your WSOL token account"],
        ["Destination", solana.publicKey.toBase58()],
        ["Bytes", String(built.bytes)],
      ],
      body: built.summary.join("\n"),
      confirmLabel: "Close and return SOL",
      onConfirm: () => {
        const run = async () => {
          const connection = new Connection(rpc, "confirmed");
          const latest = await connection.getLatestBlockhash("confirmed");
          built.transaction.recentBlockhash = latest.blockhash;
          const signed = await signSolanaTransaction(built.transaction);
          const sig = await connection.sendRawTransaction(signed.serialize(), { skipPreflight: false });
          const confirmed = await connection.confirmTransaction({
            signature: sig,
            blockhash: latest.blockhash,
            lastValidBlockHeight: latest.lastValidBlockHeight,
          }, "confirmed");
          if (confirmed.value.err) throw new Error("Closing the WSOL account failed. The tokens are still yours.");
          setRecoverWsol(false);
          return sig;
        };
        void run().then(
          (hash) => setResult(`Closed the WSOL account. Transaction ${hash}`),
          (err: unknown) => setResult(err instanceof Error ? err.message : "Wallet rejected the close."),
        );
        setPrompt(null);
      },
    });
  }

  async function launch() {
    setError(null);
    setResult(null);
    if (!storedName || !storedTicker || !identityIsStoredForm(storedName, storedTicker)) {
      setError("Name and ticker are not in the stored form yet.");
      return;
    }
    const supplyWhole = wholeSupply(supply.trim());
    const meta = metadataUri(uri);
    if (!supplyWhole || !meta || !quote) {
      setError("Supply, an https or ipfs metadata URI, and a whitelist pair are required.");
      return;
    }
    const amount = parseUnits(deposit, quote.decimals);
    if (!amount || amount > 0xffff_ffff_ffff_ffffn && chain === "solana") {
      setError("Deposit must be a positive amount in the pair asset.");
      return;
    }
    if (!live || !config.authUrl || !config.authDomain || !config.authUri) {
      setError("This chain is not configured. Mainnet is not live, so signing stays closed.");
      return;
    }
    if (chain === "solana") {
      const signSolanaMessage = solana.signMessage;
      const signSolanaTransaction = solana.signTransaction;
      if (!config.solanaCluster) {
        setError("The Solana cluster is not configured. Signing stays closed.");
        return;
      }
      if (!solana.publicKey || !signSolanaMessage || !signSolanaTransaction) {
        openConnect();
        setError("Connect a Solana wallet first.");
        return;
      }
      const held = mintRef.current;
      if (!held || !parseAddress("solana", held.address) || !config.solanaRpc || !config.solanaProgram || !config.solanaHookProgram) {
        setError(held ? "This chain is not configured. Mainnet is not live, so signing stays closed." : "A local mint is not ready yet. The secret stays in this browser.");
        return;
      }
      const listed = quoteForMint(quote.address, config.solanaQuotes);
      setBusy(true);
      try {
        await prepareSolana({
          rpc: config.solanaRpc,
          programId: config.solanaProgram,
          hookProgramId: config.solanaHookProgram,
          creator: solana.publicKey.toBase58(),
          mintAddress: held.address,
          name: storedName,
          ticker: storedTicker,
          uri: meta,
          supply: supplyWhole,
          deposit: amount,
          quote: listed,
          quotes: config.solanaQuotes,
          domain: config.authDomain,
          siteUri: config.authUri,
          authUrl: config.authUrl,
          operator: config.operatorPubkeyHex,
          signMessage: (message) => signSolanaMessage(new TextEncoder().encode(message)),
          lookupTable: config.solanaLookupTable,
          cluster: config.solanaCluster,
          signTransaction: (tx) => signSolanaTransaction(tx),
          markWrapped: () => setRecoverWsol(true),
          takeSeed: () => {
            const current = mintRef.current;
            mintRef.current = null;
            setMintAddress(null);
            setGrindEpoch((value) => value + 1);
            return current?.seed ?? null;
          },
          setPrompt,
          setExpiry,
          setResult,
        });
      } catch (err) {
        setError(err instanceof Error ? err.message : "Launch stopped.");
      } finally {
        setBusy(false);
      }
      return;
    }

    if (!isEvmChain(chain) || !evmChain) {
      setError("This chain is not an EVM launch.");
      return;
    }
    const factoryAddress = evmChain.factory;
    const rpc = evmChain.rpc;
    const multisig = evmChain.feeMultisig;
    if (!eth.address || !factoryAddress || !rpc || !multisig) {
      openConnect();
      setError(`Connect a wallet on ${evmChain.label}. The factory must be configured.`);
      return;
    }
    const selected = evmChain;
    setBusy(true);
    try {
      await prepareEvm({
        chain,
        chainId: selected.chainId,
        label: selected.label,
        configFactory: factoryAddress,
        rpc,
        multisigHint: multisig,
        creator: eth.address,
        name: storedName,
        ticker: storedTicker,
        uri: meta,
        supply: supplyWhole,
        deposit: amount,
        quote,
        domain: config.authDomain,
        siteUri: config.authUri,
        authUrl: config.authUrl,
        operator: selected.operator,
        signMessage: async (message) => signMessageAsync({ message }),
        switchChain: async () => {
          try {
            await switchChainAsync({ chainId: selected.chainId });
          } catch (err) {
            const detail = err instanceof Error ? err.message : "The wallet rejected the chain switch.";
            throw new Error(`Wallet rejected the switch to ${selected.label} (${selected.chainId}). ${detail}`);
          }
        },
        sendApprove: async (pairAsset: Address, deposit: bigint) => {
          exactPairApprove(factoryAddress as Address, deposit);
          return writeContractAsync({
            address: pairAsset,
            abi: erc20Abi,
            functionName: "approve",
            args: [factoryAddress as Address, deposit],
            chainId: selected.chainId,
          });
        },
        sendCreate: async (launchTuple, signatureHex, value) => writeContractAsync({
          address: factoryAddress as Address,
          abi: factoryAbi,
          functionName: "createCoin",
          args: [launchTuple, signatureHex],
          value,
          chainId: selected.chainId,
        }),
        setPrompt,
        setExpiry,
        setResult,
      });
    } catch (err) {
      setError(err instanceof Error ? err.message : "Launch stopped.");
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="page">
      <div className="launch-shell">
      <div className="page-head">
        <p className="kicker">Launch</p>
        <h1>Create a coin</h1>
      </div>
      <div className="launch-layout">
        <form className="launch-card" onSubmit={(event) => { event.preventDefault(); void launch(); }}>
          <div className="stepper" role="tablist" aria-label="Launch steps">
            {["Identity", "Pair", "Review"].map((label, index) => (
              <button key={label} type="button" aria-current={step === index ? "step" : undefined} onClick={() => setStep(index)}>{label}</button>
            ))}
          </div>
          <label className="field"><span>Name</span><input value={name} maxLength={64} onChange={(event) => setName(event.target.value)} autoComplete="off" /></label>
          <label className="field"><span>Ticker</span><input value={ticker} maxLength={10} onChange={(event) => setTicker(event.target.value)} autoComplete="off" /></label>
          <p className="stored">Stored as {storedName ?? "—"} / {storedTicker ?? "—"}</p>
          <label className="field"><span>Image upload</span><input type="file" accept="image/png,image/jpeg,image/webp,image/gif" onChange={(event) => { onFile(event.target.files?.[0] ?? null); event.target.value = ""; }} /></label>
          {preview ? <p className="stored">Image ready. Choose another file to replace it.</p> : null}
          {preview ? <button type="button" className="ghost adjust-image" onClick={() => setCropSrc(preview)}>Adjust image</button> : null}
          <label className="field"><span>Whole supply</span><input value={supply} inputMode="numeric" onChange={(event) => setSupply(event.target.value)} /></label>
          <label className="field"><span>Metadata URI</span><input value={uri} onChange={(event) => setUri(event.target.value)} placeholder="https://" /></label>
          <label className="field">
            <span>Pair asset</span>
            <select value={quoteIndex} onChange={(event) => setQuoteIndex(Number(event.target.value))} disabled={!quotes.length}>
              {quotes.length ? quotes.map((item, index) => (
                <option key={item.address} value={index}>{item.symbol} · {item.address}</option>
              )) : <option value={0}>No pair assets configured</option>}
            </select>
          </label>
          <label className="field"><span>Deposit amount</span><input value={deposit} inputMode="decimal" onChange={(event) => setDeposit(event.target.value)} /></label>
          <div className="switch" style={{ flexWrap: "wrap" }}>
            <span className="fine">Chain</span>
            <div className="segmented">
              <button type="button" aria-pressed={chain === "solana"} className={chain === "solana" ? "is-active" : undefined} onClick={() => { setChain("solana"); setQuoteIndex(0); setStep(0); }}>SOL</button>
              {chainChoices.map((row) => (
                <button key={row.id} type="button" aria-pressed={chain === row.id} className={chain === row.id ? "is-active" : undefined} onClick={() => { setChain(row.id); setQuoteIndex(0); setStep(1); }}>{shortChain(row.id)}</button>
              ))}
            </div>
          </div>
          {step === 2 ? (
            <>
              <p className="fine">{chain === "solana" ? "Solana" : `${evmChain?.label ?? chain} ${evmChain?.chainId ?? ""}`} · {storedName} · {storedTicker}</p>
              <p className="fine">Supply {supply} · deposit {deposit || "—"} {quote?.symbol ?? ""}{quote?.wrapNative && isEvmChain(chain) ? ` · wraps ${nativeSymbol(chain)}` : ""}</p>
              <p className="fine">Fee split is locked at 20/20/30/30. You do not choose it.</p>
              {countdown !== null ? <p className="clock">Reservation {Math.floor(countdown / 60)}:{String(countdown % 60).padStart(2, "0")}</p> : <p className="fine">A name is reserved for 10 minutes after the operator signs.</p>}
              {result ? <p className="fine">{result}</p> : null}
              {recoverWsol ? (
                <button type="button" className="ghost" onClick={() => void closeWrappedSol()}>Close WSOL account</button>
              ) : null}
            </>
          ) : null}
          {chain === "solana" ? (
            <p className="fine">
              {mintAddress
                ? `Local mint ${mintAddress}. The secret stays in this browser and is wiped after it signs.`
                : "Preparing a local mint. The secret stays in this browser."}
            </p>
          ) : null}
          {chain === "solana" && grindOn && !mintIsTagc ? (
            <p className="fine">Looking for a mint that ends in tagc. Tried {grindTried.toLocaleString()}. Launch can continue with the random mint. The key never leaves this browser.</p>
          ) : null}
          {chain === "solana" && mintAddress && !grindOn && !mintIsTagc ? (
            <button type="button" className="ghost" onClick={() => { setGrindTried(0); setGrindOn(true); }}>Grind tagc suffix (optional)</button>
          ) : null}
          {chain === "solana" && grindOn ? (
            <div className="row-actions">
              <button type="button" className="ghost" onClick={() => setGrindOn(false)}>Cancel grind</button>
              <button type="button" className="ghost" onClick={() => replaceWithRandomMint()}>Use random mint</button>
            </div>
          ) : null}
          {chain === "solana" && mintAddress && !grindOn && mintIsTagc ? (
            <button type="button" className="ghost" onClick={() => replaceWithRandomMint()}>Use random mint</button>
          ) : null}
          {error ? <p className="error" role="alert">{error}</p> : null}
          <div className="row-actions">
            <button type="submit" className="primary" disabled={busy}>{busy ? "Working" : "Launch"}</button>
          </div>
          {!live ? <p className="fine">Coming soon. Addresses for this chain are not set, so the button will not open a wallet.</p> : null}
        </form>
        <aside className="preview">
          <div className="shot">{preview ? (
            // eslint-disable-next-line @next/next/no-img-element -- blob preview, static export has no image optimizer
            <img src={preview} alt="" />
          ) : <Portrait id="launch" />}</div>
          <strong>${storedTicker ?? "COIN"}</strong>
        </aside>
      </div>
      </div>
      {cropSrc ? (
        <ImageCropDialog
          key={cropSrc}
          src={cropSrc}
          onApply={applyCrop}
          onCancel={() => clearCropSource()}
        />
      ) : null}
      {prompt ? (
        <SummaryDialog
          key={`${prompt.title}:${prompt.confirmLabel ?? ""}`}
          title={prompt.title}
          rows={prompt.rows}
          body={prompt.body}
          confirmLabel={prompt.confirmLabel}
          onConfirm={prompt.onConfirm}
          onClose={() => { prompt.onClose?.(); setPrompt(null); }}
        />
      ) : null}
    </div>
  );
}

function localMint(): { address: string; seed: Uint8Array } | null {
  const candidate = grindTagcCandidate();
  try {
    const address = addressForSeed(candidate.seed);
    if (address !== candidate.address) {
      candidate.seed.fill(0);
      return null;
    }
    return { address, seed: candidate.seed };
  } catch {
    candidate.seed.fill(0);
    return null;
  }
}

function shortChain(id: EvmChainId): string {
  switch (id) {
    case "robinhood": return "RBH";
    case "bsc": return "BSC";
    case "bsc-testnet": return "tBSC";
    case "base": return "BASE";
    case "base-sepolia": return "SEP";
  }
}

async function prepareEvm(args: {
  chain: EvmChainId;
  chainId: number;
  label: string;
  configFactory: string;
  rpc: string;
  multisigHint: string;
  creator: string;
  name: string;
  ticker: string;
  uri: string;
  supply: bigint;
  deposit: bigint;
  quote: QuoteAsset;
  domain: string;
  siteUri: string;
  authUrl: string;
  operator: string | null;
  signMessage: (message: string) => Promise<Hex>;
  switchChain: () => Promise<void>;
  sendApprove: (pairAsset: Address, deposit: bigint) => Promise<Hex>;
  sendCreate: (launchTuple: LaunchTuple, signatureHex: Hex, value: bigint) => Promise<Hex>;
  setPrompt: (prompt: Prompt | null) => void;
  setExpiry: (expiry: number) => void;
  setResult: (value: string) => void;
}) {
  if (!isAddress(args.creator) || !isAddress(args.configFactory) || !isAddress(args.quote.address)) {
    throw new Error("An EVM address is not valid.");
  }
  const client = createPublicClient({ transport: http(args.rpc) });
  const factory = args.configFactory as Address;
  const [creationCode, multisig, weth] = await Promise.all([
    client.readContract({ address: factory, abi: factoryAbi, functionName: "coinCreationCode" }),
    client.readContract({ address: factory, abi: factoryAbi, functionName: "multisig" }),
    client.readContract({ address: factory, abi: factoryAbi, functionName: "weth" }),
  ]);
  if (multisig.toLowerCase() !== args.multisigHint.toLowerCase()) {
    throw new Error("Factory multisig does not match the configured multisig.");
  }
  const hash = initCodeHash(creationCode, {
    factory,
    creator: args.creator as Address,
    pair: args.quote.address as Address,
    multisig,
    name: args.name,
    ticker: args.ticker,
    uri: args.uri,
    supplyWhole: args.supply,
    pairDeposit: args.deposit,
  });
  const found = grindSalt(factory, hash);
  if (!found) throw new Error("No 7a6c salt was found.");
  const creator = parseAddress(args.chain, args.creator);
  const coin = parseAddress(args.chain, found.address);
  const pair = parseAddress(args.chain, args.quote.address);
  const program = parseAddress(args.chain, factory);
  if (!creator || !coin || !pair || !program) throw new Error("Address parsing failed.");
  const fields: LaunchFields = {
    chain: args.chain,
    creator,
    coin,
    pair,
    name: args.name,
    ticker: args.ticker,
    supply: args.supply,
    deposit: args.deposit,
    solanaCluster: "mainnet",
    program: program.wire,
    domain: args.domain,
    uri: args.siteUri,
    metadataUri: args.uri,
  };
  const issued = await postJson(`${args.authUrl.replace(/\/$/, "")}/v1/challenge`, {
    chain: args.chain,
    creator: creator.canonical,
    coin: coin.canonical,
    pair_asset: pair.canonical,
    name: args.name,
    ticker: args.ticker,
    supply: args.supply.toString(),
    pair_deposit: args.deposit.toString(),
    metadata_uri: args.uri,
  });
  if (!issued || typeof issued !== "object") throw new Error("Challenge was empty.");
  const row = issued as Record<string, unknown>;
  if (typeof row.nonce !== "string" || typeof row.message !== "string" || typeof row.expires_at !== "number") {
    throw new Error("Challenge was not in the expected shape.");
  }
  const challengeError = validateChallenge(fields, { nonce: row.nonce, message: row.message, expiresAt: row.expires_at }, Math.floor(Date.now() / 1000));
  if (challengeError) throw new Error(challengeError);
  await new Promise<void>((resolve, reject) => {
    const timer = window.setTimeout(() => reject(new Error("Challenge was not signed.")), 120_000);
    args.setPrompt({
      title: "Sign the challenge",
      rows: [
        ["Chain", `${args.label} ${args.chainId}`],
        ["Coin", found.address],
        ["Name", `${args.name} / ${args.ticker}`],
        ["Pair", `${args.quote.symbol} ${args.quote.address}`],
        ["Deposit", args.deposit.toString()],
        ["Supply", args.supply.toString()],
        ["URI", args.uri],
      ],
      body: row.message as string,
      confirmLabel: "Sign challenge",
      onConfirm: () => { window.clearTimeout(timer); resolve(); },
      onClose: () => { window.clearTimeout(timer); reject(new Error("Closed before signing.")); },
    });
  });
  args.setPrompt(null);
  await args.switchChain();
  const signature = await args.signMessage(row.message as string);
  const authorized = await postJson(`${args.authUrl.replace(/\/$/, "")}/v1/launch`, {
    chain: args.chain,
    creator: creator.canonical,
    coin: coin.canonical,
    pair_asset: pair.canonical,
    name: args.name,
    ticker: args.ticker,
    supply: args.supply.toString(),
    pair_deposit: args.deposit.toString(),
    challenge_nonce: row.nonce,
    creator_signature: signature.slice(2),
  });
  const auth = parseAuthorization(authorized);
  if (!auth || auth.chain !== args.chain) throw new Error("Authorization was not in the expected shape.");
  if (!args.operator) throw new Error("The operator public key is not configured.");
  const authError = await validateAuthorization(fields, auth, args.operator, Math.floor(Date.now() / 1000));
  if (authError) throw new Error(authError);
  args.setExpiry(auth.expiry);
  const nonce = hexToBytes(auth.nonceHex);
  const sig = hexToBytes(auth.signatureHex);
  if (!nonce || !sig) throw new Error("Authorization bytes are not well formed.");
  const launch: LaunchTuple = {
    name: args.name,
    ticker: args.ticker,
    uri: args.uri,
    supplyWhole: args.supply,
    pairDeposit: args.deposit,
    pairAsset: args.quote.address as Address,
    expiry: BigInt(auth.expiry),
    nonce: `0x${bytesToHex(nonce)}`,
    salt: found.salt,
  };
  const call = createCoinCall(launch, `0x${bytesToHex(sig)}`, weth);
  let simulation = "Simulation did not run.";
  try {
    await client.call({ account: args.creator as Address, to: factory, data: call.data, value: call.value });
    simulation = "Local eth_call succeeded.";
  } catch (err) {
    simulation = err instanceof Error ? err.message : "eth_call reverted.";
    args.setPrompt({
      title: "Simulation failed",
      rows: [
        ["Factory", factory],
        ["Coin", found.address],
        ["Pair", `${args.quote.symbol} ${args.quote.address}`],
        ["Deposit", args.deposit.toString()],
        ["Supply", args.supply.toString()],
        ["URI", args.uri],
        ["Value", call.value.toString()],
      ],
      body: `${simulation}\n\ncreateCoin rejected the call. Nothing was sent.`,
    });
    return;
  }
  args.setResult(`Simulated createCoin for ${found.address}. ${simulation} Ask the wallet only after you accept the summary.`);
  args.setPrompt({
    title: "Create the coin",
    rows: [
      ["To", factory],
      ["Coin", found.address],
      ["Pair", `${args.quote.symbol} ${args.quote.address}`],
      ["Deposit", `${args.deposit.toString()} base units`],
      ["Supply", `${args.supply.toString()} whole tokens`],
      ["URI", args.uri],
      ["Value", `${call.value.toString()} wei`],
      ["Approve", call.value === 0n ? `exactly ${args.deposit.toString()} of the pair, then createCoin` : "none, the pair is wrapped from the transaction value"],
      ["Chain id", chainAuthId(args.chain, "mainnet")],
    ],
    body: simulation,
    confirmLabel: "Open wallet",
    onConfirm: () => {
      const run = async () => {
        if (call.value === 0n) await args.sendApprove(args.quote.address as Address, args.deposit);
        return args.sendCreate(launch, `0x${bytesToHex(sig)}`, call.value);
      };
      void run().then(
        (hash) => args.setResult(`Transaction ${hash}`),
        (err: unknown) => args.setResult(err instanceof Error ? err.message : "Wallet rejected the transaction."),
      );
      args.setPrompt(null);
    },
  });
}

async function prepareSolana(args: {
  rpc: string;
  programId: string;
  hookProgramId: string;
  creator: string;
  mintAddress: string;
  name: string;
  ticker: string;
  uri: string;
  supply: bigint;
  deposit: bigint;
  quote: QuoteAsset;
  quotes: readonly QuoteAsset[];
  domain: string;
  siteUri: string;
  authUrl: string;
  operator: string | null;
  cluster: "mainnet" | "devnet" | "localnet";
  lookupTable: string | null;
  signMessage: (message: string) => Promise<Uint8Array>;
  signTransaction: (tx: Transaction | VersionedTransaction) => Promise<Transaction | VersionedTransaction>;
  markWrapped: () => void;
  takeSeed: () => Uint8Array | null;
  setPrompt: (prompt: Prompt | null) => void;
  setExpiry: (expiry: number) => void;
  setResult: (value: string) => void;
}) {
  const listed = quoteForMint(args.quote.address, args.quotes);
  if (listed.decimals !== args.quote.decimals || listed.tokenProgram !== args.quote.tokenProgram || listed.wrapNative !== args.quote.wrapNative) {
    throw new Error("Pair asset is not on the configured whitelist.");
  }
  const creator = parseAddress("solana", args.creator);
  const coin = parseAddress("solana", args.mintAddress);
  const pair = parseAddress("solana", listed.address);
  const program = parseAddress("solana", args.programId);
  if (!creator || !coin || !pair || !program) throw new Error("Address parsing failed.");
  if (!args.lookupTable) {
    args.setPrompt({
      title: "Lookup table is not configured",
      rows: [
        ["Program", args.programId],
        ["Coin", coin.canonical],
      ],
      body: "create_coin uses a v0 transaction and an address lookup table of static accounts. That address is not set, so signing stays closed. Nothing was sent to the launch server. The mint key stayed in this browser.",
    });
    return;
  }
  const connection = new Connection(args.rpc, "confirmed");
  const loaded = await connection.getAddressLookupTable(new PublicKey(args.lookupTable));
  if (!loaded.value) throw new Error("Address lookup table was not found. Signing stays closed.");
  const lookup = loaded.value;
  assertLookupCovers(lookup, new PublicKey(args.programId));
  if (!listed.wrapNative) {
    const tokenProgram = quoteTokenProgram(listed.tokenProgram);
    const ata = associatedTokenAddress(new PublicKey(creator.canonical), new PublicKey(listed.address), tokenProgram);
    const info = await connection.getAccountInfo(ata);
    if (!info) {
      throw new Error("The pair token account does not exist. Nothing was created and nothing was sent to the launch server.");
    }
    if (!info.owner.equals(tokenProgram)) throw new Error("Pair token account is not owned by the configured token program.");
  }
  const probeNonce = new Uint8Array(32);
  const probeMessage = canonicalMessage({
    chainId: chainAuthId("solana", args.cluster),
    program: program.wire,
    creator: creator.wire,
    coin: coin.wire,
    pair: pair.wire,
    name: args.name,
    ticker: args.ticker,
    uri: args.uri,
    supplyWhole: args.supply,
    pairDeposit: args.deposit,
    expiry: 0n,
    nonce: probeNonce,
  });
  const probe = buildCreateCoinTx({
    configuredProgram: args.programId,
    tamtryProgram: args.programId,
    hookProgram: args.hookProgramId,
    creator: creator.canonical,
    mint: coin.canonical,
    quoteMint: listed.address,
    quoteTokenProgram: listed.tokenProgram,
    wrapNative: listed.wrapNative,
    name: args.name,
    ticker: args.ticker,
    uri: args.uri,
    supplyWhole: args.supply,
    quoteDeposit: args.deposit,
    expiry: 0n,
    nonce: probeNonce,
    operator: new Uint8Array(32),
    signature: new Uint8Array(64),
    message: probeMessage,
    lookup,
  });
  if (!probe.fits) {
    args.setPrompt({
      title: "Transaction does not fit",
      rows: [
        ["Program", args.programId],
        ["Coin", coin.canonical],
        ["Pair", `${listed.symbol} ${listed.address}`],
        ["Deposit", `${args.deposit.toString()} base units`],
        ["Supply", `${args.supply.toString()} whole tokens`],
        ["URI", args.uri],
        ["Bytes", String(probe.bytes)],
      ],
      body: `This create transaction is ${probe.bytes} bytes. Solana allows 1232, with margin. Signing stays closed. Nothing was sent to the launch server. The mint key stayed in this browser.`,
    });
    return;
  }
  const fields: LaunchFields = {
    chain: "solana",
    creator,
    coin,
    pair,
    name: args.name,
    ticker: args.ticker,
    supply: args.supply,
    deposit: args.deposit,
    solanaCluster: args.cluster,
    program: program.wire,
    domain: args.domain,
    uri: args.siteUri,
    metadataUri: args.uri,
  };
  const issued = await postJson(`${args.authUrl.replace(/\/$/, "")}/v1/challenge`, {
    chain: "solana",
    creator: creator.canonical,
    coin: coin.canonical,
    pair_asset: pair.canonical,
    name: args.name,
    ticker: args.ticker,
    supply: args.supply.toString(),
    pair_deposit: args.deposit.toString(),
    metadata_uri: args.uri,
  });
  if (!issued || typeof issued !== "object") throw new Error("Challenge was empty.");
  const row = issued as Record<string, unknown>;
  const nonce = row.nonce;
  const message = row.message;
  const expiresAt = row.expires_at;
  if (typeof nonce !== "string" || typeof message !== "string" || typeof expiresAt !== "number") {
    throw new Error("Challenge was not in the expected shape.");
  }
  const challengeError = validateChallenge(fields, { nonce, message, expiresAt }, Math.floor(Date.now() / 1000));
  if (challengeError) throw new Error(challengeError);
  await new Promise<void>((resolve, reject) => {
    const timer = window.setTimeout(() => reject(new Error("Challenge was not signed.")), 120_000);
    args.setPrompt({
      title: "Sign the challenge",
      rows: [
        ["Chain", "Solana"],
        ["Coin", args.mintAddress],
        ["Name", `${args.name} / ${args.ticker}`],
        ["Pair", `${listed.symbol} ${listed.address}`],
        ["Deposit", args.deposit.toString()],
        ["Supply", args.supply.toString()],
        ["URI", args.uri],
      ],
      body: message,
      confirmLabel: "Sign challenge",
      onConfirm: () => { window.clearTimeout(timer); resolve(); },
      onClose: () => { window.clearTimeout(timer); reject(new Error("Closed before signing.")); },
    });
  });
  args.setPrompt(null);
  const signature = await args.signMessage(message);
  if (signature.length !== 64) throw new Error("Wallet signature is not an ed25519 signature.");
  const authorized = await postJson(`${args.authUrl.replace(/\/$/, "")}/v1/launch`, {
    chain: "solana",
    creator: creator.canonical,
    coin: coin.canonical,
    pair_asset: pair.canonical,
    name: args.name,
    ticker: args.ticker,
    supply: args.supply.toString(),
    pair_deposit: args.deposit.toString(),
    challenge_nonce: nonce,
    creator_signature: bytesToHex(signature),
  });
  const auth = parseAuthorization(authorized);
  if (!auth || auth.chain !== "solana") throw new Error("Authorization was not in the expected shape.");
  if (!args.operator) throw new Error("The operator public key is not configured.");
  const authError = await validateAuthorization(fields, auth, args.operator, Math.floor(Date.now() / 1000));
  if (authError) throw new Error(authError);
  args.setExpiry(auth.expiry);
  const nonceBytes = hexToBytes(auth.nonceHex);
  const operator = hexToBytes(args.operator);
  const sig = hexToBytes(auth.signatureHex);
  const messageBytes = hexToBytes(auth.messageHex);
  if (!nonceBytes || !operator || !sig || !messageBytes) throw new Error("Authorization bytes are not well formed.");
  const built = buildCreateCoinTx({
    configuredProgram: args.programId,
    tamtryProgram: args.programId,
    hookProgram: args.hookProgramId,
    creator: creator.canonical,
    mint: coin.canonical,
    quoteMint: listed.address,
    quoteTokenProgram: listed.tokenProgram,
    wrapNative: listed.wrapNative,
    name: args.name,
    ticker: args.ticker,
    uri: args.uri,
    supplyWhole: args.supply,
    quoteDeposit: args.deposit,
    expiry: BigInt(auth.expiry),
    nonce: nonceBytes,
    operator,
    signature: sig,
    message: messageBytes,
    lookup,
  });
  if (listed.wrapNative) {
    const owner = new PublicKey(creator.canonical);
    const ata = associatedTokenAddress(owner, WSOL_MINT, TOKEN_PROGRAM);
    const info = await connection.getAccountInfo(ata);
    if (info && !info.owner.equals(TOKEN_PROGRAM)) {
      throw new Error("WSOL account is not owned by the token program. Create was not sent.");
    }
    if (info) {
      const problem = wsolAccountProblem(new Uint8Array(info.data), owner.toBytes());
      if (problem) throw new Error(problem);
    }
    const balance = info ? splTokenAmount(new Uint8Array(info.data)) : null;
    const need = wsolShortfall(balance, args.deposit);
    if (need.lamports > 0n) {
      const setup = buildWsolWrapTx({
        tamtryProgram: args.programId,
        owner: creator.canonical,
        lamports: need.lamports,
        ataExists: need.ataExists,
      });
      await new Promise<void>((resolve, reject) => {
        args.setPrompt({
          title: "Wrap SOL first",
          rows: [
            ["From", creator.canonical],
            ["To", "Your WSOL account"],
            ["Lamports", need.lamports.toString()],
            ["Bytes", String(setup.bytes)],
          ],
          body: setup.summary.join("\n"),
          confirmLabel: "Wrap SOL",
          onConfirm: () => resolve(),
          onClose: () => reject(new Error("Closed before wrapping. No SOL was moved.")),
        });
      });
      args.setPrompt(null);
      const latestWrap = await connection.getLatestBlockhash("confirmed");
      setup.transaction.recentBlockhash = latestWrap.blockhash;
      const signedWrap = await args.signTransaction(setup.transaction);
      if (!(signedWrap instanceof Transaction)) throw new Error("Wrap signature was not a legacy transaction.");
      const wrapSig = await connection.sendRawTransaction(signedWrap.serialize(), { skipPreflight: false });
      args.markWrapped();
      const wrapped = await connection.confirmTransaction({
        signature: wrapSig,
        blockhash: latestWrap.blockhash,
        lastValidBlockHeight: latestWrap.lastValidBlockHeight,
      }, "confirmed");
      if (wrapped.value.err) {
        throw new Error("Wrapping SOL did not confirm. Create was not sent. Close the WSOL account to return any SOL that landed.");
      }
    }
  }
  const summary: SummaryRow[] = [
    ["Program", args.programId],
    ["Coin", coin.canonical],
    ["Pair", `${listed.symbol} ${listed.address}`],
    ["Deposit", `${args.deposit.toString()} base units`],
    ["Supply", `${args.supply.toString()} whole tokens`],
    ["URI", args.uri],
    ["Bytes", String(built.bytes)],
  ];
  if (!built.fits) {
    args.setPrompt({
      title: "Transaction does not fit",
      rows: summary,
      body: `This create transaction is ${built.bytes} bytes. Solana allows 1232, with margin. Signing stays closed. The mint key stayed in this browser. If SOL was wrapped, close the WSOL account to get it back.`,
    });
    return;
  }
  if (!built.versioned || !built.lookup) throw new Error("Create transaction is not versioned.");
  const latest = await connection.getLatestBlockhash("confirmed");
  const simulation = await simulateLegacy(args.rpc, {
    ...built,
    versioned: compileVersioned(new PublicKey(creator.canonical), built.instructions, built.lookup, latest.blockhash),
  });
  if (!simulation.startsWith("Simulation succeeded")) {
    args.setPrompt({
      title: "Simulation failed",
      rows: summary,
      body: `${simulation}\n\nNothing was sent to a wallet.`,
    });
    return;
  }
  args.setResult(`Simulated create_coin for ${coin.canonical}. ${simulation}`);
  args.setPrompt({
    title: "Create the coin",
    rows: summary,
    body: simulation,
    confirmLabel: "Open wallet",
    onConfirm: () => {
      const run = async () => {
        const fresh = await connection.getLatestBlockhash("confirmed");
        const versioned = compileVersioned(
          new PublicKey(creator.canonical),
          built.instructions,
          built.lookup!,
          fresh.blockhash,
        );
        const seed = args.takeSeed();
        if (!seed) throw new Error("The local mint key is gone.");
        partialSignMint(versioned, seed);
        const signed = await args.signTransaction(versioned);
        if (!(signed instanceof VersionedTransaction)) throw new Error("Create signature was not a versioned transaction.");
        return connection.sendRawTransaction(signed.serialize(), { skipPreflight: false });
      };
      void run().then(
        (hash) => args.setResult(`Transaction ${hash}. If WSOL rent is left in your account, close it to take the SOL back.`),
        (err: unknown) => args.setResult(err instanceof Error ? err.message : "Wallet rejected the transaction. If SOL was wrapped, close the WSOL account to get it back."),
      );
      args.setPrompt(null);
    },
  });
}

export async function simulateLegacy(rpc: string, tx: ReturnType<typeof buildCreateCoinTx>): Promise<string> {
  if (!tx.fits) return `Packet is ${tx.bytes} bytes, over the 1232 byte limit.`;
  const connection = new Connection(rpc, "confirmed");
  const target = tx.versioned ?? tx.transaction;
  if ("version" in target) {
    const result = await connection.simulateTransaction(target, { sigVerify: false, replaceRecentBlockhash: true });
    if (result.value.err) return `Simulation failed: ${JSON.stringify(result.value.err)}`;
    return "Simulation succeeded.";
  }
  const result = await connection.simulateTransaction(target);
  if (result.value.err) return `Simulation failed: ${JSON.stringify(result.value.err)}`;
  return "Simulation succeeded.";
}
