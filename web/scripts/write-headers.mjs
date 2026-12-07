import { writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { headersFile } from "../security/policy.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const body = headersFile(process.env);
writeFileSync(join(root, "out", "_headers"), body);
