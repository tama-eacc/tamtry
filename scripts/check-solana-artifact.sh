#!/bin/sh
# Confirm a tamtry-solana build contains exactly one cluster chain id.
# Usage: scripts/check-solana-artifact.sh path/to/tamtry_solana.so mainnet|devnet|localnet
set -eu

so=${1:-}
cluster=${2:-}
case "$so" in
  *keypair*|*keys/*|*.json)
    echo "refusing a key or json path" >&2
    exit 1
    ;;
esac
case "$cluster" in
  mainnet|devnet|localnet) ;;
  *)
    echo "cluster must be mainnet, devnet, or localnet" >&2
    exit 1
    ;;
esac
if [ ! -f "$so" ]; then
  echo "artifact not found" >&2
  exit 1
fi

python3 - "$so" "solana-$cluster" <<'PY'
import sys
data = open(sys.argv[1], "rb").read()
expected = sys.argv[2].encode()
ids = [b"solana-mainnet", b"solana-devnet", b"solana-localnet"]
found = [item.decode() for item in ids if item in data]
if found != [expected.decode()]:
    print("artifact chain ids", found, "expected", expected.decode(), file=sys.stderr)
    sys.exit(1)
print(expected.decode())
PY
