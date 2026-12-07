/**
 * After `next build`, hash every inline script and style in `out/` and
 * write those hashes into `out/_headers`. The committed policy has no
 * unsafe-inline for scripts. Hashes are build output, not source.
 */
import { readFileSync, writeFileSync, readdirSync, statSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { headersFile, injectHashes } from "../security/policy.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const outDir = join(root, "out");

function walk(dir, acc) {
  for (const name of readdirSync(dir)) {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) walk(path, acc);
    else if (name.endsWith(".html")) acc.push(path);
  }
  return acc;
}

function bodies(html, tag) {
  const re = new RegExp(`<${tag}(?![^>]*\\bsrc=)[^>]*>([\\s\\S]*?)<\\/${tag}>`, "gi");
  const found = [];
  for (const match of html.matchAll(re)) found.push(match[1] ?? "");
  return found;
}

const files = walk(outDir, []);
const scripts = [];
const styles = [];
for (const file of files) {
  const html = readFileSync(file, "utf8");
  scripts.push(...bodies(html, "script"));
  styles.push(...bodies(html, "style"));
}

const base = headersFile(process.env);
const policyLine = base.split("\n").find((line) => line.trimStart().startsWith("Content-Security-Policy:"));
if (!policyLine) throw new Error("missing CSP");
const policy = policyLine.trim().slice("Content-Security-Policy:".length).trim();
const nextPolicy = injectHashes(policy, scripts, styles);
if (/script-src[^;]*'unsafe-inline'/.test(nextPolicy) || nextPolicy.includes("'unsafe-eval'")) {
  throw new Error("CSP gained an unsafe script source");
}
const nextFile = base.replace(policy, nextPolicy);
for (const line of nextFile.split("\n")) {
  if (line.length > 8000) {
    throw new Error(`Header line is ${line.length} characters, over the Cloudflare Pages budget`);
  }
}
writeFileSync(join(outDir, "_headers"), nextFile);
const uniqueScripts = new Set(scripts).size;
console.log(`csp: ${files.length} html, ${scripts.length} inline scripts (${uniqueScripts} unique), ${styles.length} inline styles, ${nextPolicy.length} csp chars`);
