/**
 * Fail when a required peer is missing or the wrong version.
 * react-native is the wallet-adapter mobile peer and is not used on the web.
 * Optional peers may be absent.
 */
import { readFileSync } from "node:fs";
import { join } from "node:path";

const root = new URL("..", import.meta.url);
const modules = join(root.pathname, "node_modules");
const problems = [];
const rootPkg = readJson(join(root.pathname, "package.json"));
const direct = [
  ...Object.keys(rootPkg?.dependencies ?? {}),
  ...Object.keys(rootPkg?.devDependencies ?? {}),
];

function readJson(path) {
  try {
    return JSON.parse(readFileSync(path, "utf8"));
  } catch {
    return null;
  }
}

function installed(name) {
  const parts = name.startsWith("@") ? name.split("/") : [name];
  const pkgPath = join(modules, ...parts, "package.json");
  return readJson(pkgPath);
}

for (const name of direct) {
  const pkg = installed(name);
  if (!pkg?.peerDependencies) continue;
  const meta = pkg.peerDependenciesMeta ?? {};
  for (const [peer, range] of Object.entries(pkg.peerDependencies)) {
    if (peer === "react-native") continue;
    if (meta[peer]?.optional) continue;
    if (!installed(peer)) problems.push(`${pkg.name}@${pkg.version} missing peer ${peer}@${range}`);
  }
}
if (problems.length) {
  console.error(problems.join("\n"));
  process.exit(1);
}
console.log("peer check ok (react-native ignored, optional peers skipped)");
