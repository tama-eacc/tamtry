import type { NextConfig } from "next";
import { headerPairs } from "./security/policy.mjs";

const nextConfig: NextConfig = {
  output: "export",
  trailingSlash: true,
  poweredByHeader: false,
  reactStrictMode: true,
  images: { unoptimized: true },
  // Static export does not emit these. Cloudflare Pages reads public/_headers,
  // which is generated from the same list. `next dev` / `next start` still apply them.
  async headers() {
    return [
      {
        source: "/:path*",
        headers: headerPairs(process.env),
      },
    ];
  },
  // Production builds already pass `--webpack`. Keep the same bundler in
  // `next dev` so these Node fallbacks apply and Next.js 16 does not refuse
  // to start over a webpack config with Turbopack as the default.
  webpack: (config) => {
    config.resolve.fallback = {
      ...(config.resolve.fallback ?? {}),
      fs: false,
      net: false,
      tls: false,
    };
    return config;
  },
};

export default nextConfig;
