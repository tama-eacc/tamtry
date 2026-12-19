import { createHash } from "node:crypto";

/**
 * Security headers for Cloudflare Pages (`_headers`) and next.config.
 * Single source so the two copies cannot drift.
 *
 * Script policy is `'self'` plus sha256 hashes added after the static export.
 * There is no unsafe-eval and no unsafe-inline for scripts.
 * style-src-attr allows inline style attributes because pointer parallax and
 * motion set CSS variables at runtime. Style sheets themselves stay `'self'`
 * plus hashes of any style elements the build emits.
 */

const HEADER_ORDER = [
  "Content-Security-Policy",
  "Strict-Transport-Security",
  "X-Frame-Options",
  "X-Content-Type-Options",
  "Referrer-Policy",
  "Permissions-Policy",
  "Cross-Origin-Opener-Policy",
  "Cross-Origin-Resource-Policy",
  "X-Permitted-Cross-Domain-Policies",
];

export function endpointOrigin(raw, production = false) {
  if (typeof raw !== "string") return null;
  const trimmed = raw.trim();
  if (!trimmed || trimmed.length > 256) return null;
  let url;
  try {
    url = new URL(trimmed);
  } catch {
    return null;
  }
  if (url.username || url.password || url.hash) return null;
  if (url.protocol !== "https:" && url.protocol !== "http:") return null;
  const local = url.hostname === "127.0.0.1" || url.hostname === "localhost" || url.hostname === "::1";
  if (production && (local || url.protocol !== "https:")) return null;
  if (url.protocol === "http:" && !local) return null;
  return url.origin;
}

export function imageOrigins(raw) {
  if (typeof raw !== "string" || !raw.trim()) return [];
  const out = [];
  for (const part of raw.split(",")) {
    const host = part.trim().toLowerCase();
    if (!host || host.length > 253 || host.includes("*") || host.includes("/")) continue;
    if (!/^[a-z0-9.-]+$/.test(host)) continue;
    const origin = endpointOrigin(`https://${host}`);
    if (origin && !out.includes(origin)) out.push(origin);
  }
  return out;
}

export function connectSrc(env) {
  const production = env?.NODE_ENV === "production";
  const origins = ["'self'"];
  const keys = [
    "NEXT_PUBLIC_TAMTRY_SOLANA_RPC_URL",
    "NEXT_PUBLIC_TAMTRY_ROBINHOOD_RPC_URL",
    "NEXT_PUBLIC_TAMTRY_BSC_RPC_URL",
    "NEXT_PUBLIC_TAMTRY_BSC_TESTNET_RPC_URL",
    "NEXT_PUBLIC_TAMTRY_BASE_RPC_URL",
    "NEXT_PUBLIC_TAMTRY_BASE_SEPOLIA_RPC_URL",
    "NEXT_PUBLIC_TAMTRY_AUTH_URL",
    "NEXT_PUBLIC_TAMTRY_INDEXER_URL",
  ];
  for (const key of keys) {
    const origin = endpointOrigin(env?.[key] ?? "", production);
    if (origin && !origins.includes(origin)) origins.push(origin);
  }
  for (const origin of imageOrigins(env?.NEXT_PUBLIC_TAMTRY_IMAGE_HOSTS ?? "")) {
    if (!origins.includes(origin)) origins.push(origin);
  }
  return origins.join(" ");
}

export function contentSecurityPolicy(env, hashes = {}) {
  // `next dev` injects inline boot scripts and uses eval for React Refresh.
  // Production stays hash-only: no unsafe-inline and no unsafe-eval.
  const development = env?.NODE_ENV === "development";
  const scriptHashes = (hashes.scripts ?? []).map((h) => `'sha256-${h}'`).join(" ");
  const styleHashes = (hashes.styles ?? []).map((h) => `'sha256-${h}'`).join(" ");
  const scriptSrc = development
    ? ["'self'", "'unsafe-eval'", "'unsafe-inline'", scriptHashes].filter(Boolean).join(" ")
    : ["'self'", scriptHashes].filter(Boolean).join(" ");
  const styleSrc = development
    ? ["'self'", "'unsafe-inline'", styleHashes].filter(Boolean).join(" ")
    : ["'self'", styleHashes].filter(Boolean).join(" ");
  const connect = development ? `${connectSrc(env)} ws: wss:` : connectSrc(env);
  const directives = [
    "default-src 'none'",
    `script-src ${scriptSrc}`,
    `style-src ${styleSrc}`,
    "style-src-attr 'unsafe-inline'",
    "img-src 'self' blob:",
    "font-src 'self'",
    `connect-src ${connect}`,
    "frame-src 'none'",
    "frame-ancestors 'none'",
    "object-src 'none'",
    "base-uri 'none'",
    "form-action 'self'",
    "manifest-src 'self'",
    "worker-src 'self'",
  ];
  // HTTP localhost would otherwise be upgraded and the dev server would break.
  if (!development) directives.push("upgrade-insecure-requests");
  return directives.join("; ");
}

export function headerPairs(env, hashes) {
  const values = {
    "Content-Security-Policy": contentSecurityPolicy(env, hashes),
    "Strict-Transport-Security": "max-age=31536000; includeSubDomains",
    "X-Frame-Options": "DENY",
    "X-Content-Type-Options": "nosniff",
    "Referrer-Policy": "no-referrer",
    "Permissions-Policy":
      "accelerometer=(), autoplay=(), camera=(), display-capture=(), geolocation=(), gyroscope=(), microphone=(), payment=(), usb=(), interest-cohort=()",
    "Cross-Origin-Opener-Policy": "same-origin-allow-popups",
    "Cross-Origin-Resource-Policy": "same-origin",
    "X-Permitted-Cross-Domain-Policies": "none",
  };
  return HEADER_ORDER.map((key) => ({ key, value: values[key] }));
}

export function headersFile(env, hashes) {
  const lines = ["/*"];
  for (const { key, value } of headerPairs(env, hashes)) {
    lines.push(`  ${key}: ${value}`);
  }
  lines.push("");
  return lines.join("\n");
}

export function injectHashes(policy, scriptBodies, styleBodies) {
  const scripts = [...new Set(scriptBodies)].map(sha256Base64);
  const styles = [...new Set(styleBodies)].map(sha256Base64);
  let next = policy;
  if (scripts.length) {
    next = next.replace("script-src 'self'", `script-src 'self' ${scripts.map((h) => `'sha256-${h}'`).join(" ")}`);
  }
  if (styles.length) {
    next = next.replace("style-src 'self'", `style-src 'self' ${styles.map((h) => `'sha256-${h}'`).join(" ")}`);
  }
  return next;
}

export function sha256Base64(text) {
  return createHash("sha256").update(text, "utf8").digest("base64");
}
