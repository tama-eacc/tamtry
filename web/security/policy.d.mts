type Env = Record<string, string | undefined>;

export function endpointOrigin(raw: string | undefined, production?: boolean): string | null;
export function imageOrigins(raw: string | undefined): string[];
export function connectSrc(env: Env | undefined): string;
export function contentSecurityPolicy(
  env: Env | undefined,
  hashes?: { scripts?: string[]; styles?: string[] },
): string;
export function headerPairs(
  env: Env | undefined,
  hashes?: { scripts?: string[]; styles?: string[] },
): { key: string; value: string }[];
export function headersFile(
  env: Env | undefined,
  hashes?: { scripts?: string[]; styles?: string[] },
): string;
export function injectHashes(policy: string, scriptBodies: string[], styleBodies: string[]): string;
export function sha256Base64(text: string): string;
