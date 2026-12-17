#!/usr/bin/env python3
"""Fail the build on a new high or medium Slither finding in evm/src.

Test mocks and OpenZeppelin are out of scope. The allowlist is the set of
findings reviewed for this repository. Each one is a detector false positive,
not a suppressed bug. A new id fails until someone reviews it.
"""

import json
import sys

# (detector, function or contract fragment that must appear in the description)
ALLOWED = {
    (
        "arbitrary-send-eth",
        "TamtryFactory._wrapAndSend",
    ): "IWETH(weth).deposit wraps msg.value. weth is the immutable wrapped-native token, not a user.",
    (
        "reentrancy-balance",
        "TamtryFactory._wrapAndSend",
    ): "The balance read after deposit is the fee-on-transfer check. createCoin is nonReentrant.",
    (
        "incorrect-equality",
        "TamtryCoin._creditHolder",
    ): "Equality with zero selects the dust branch. It is not a balance the caller can force equal to a target.",
    (
        "incorrect-equality",
        "TamtryCoin._accrual",
    ): "delta == 0 means the holder was already paid through the current index.",
    (
        "locked-ether",
        "TamtryCoin.receive",
    ): "receive() reverts. The coin does not keep ether.",
    (
        "unused-return",
        "TamtryFactory.createCoin",
    ): "tryRecoverCalldata's error is checked. The discarded third field is unused by that API.",
}


def production(description: str) -> bool:
    return "(src/" in description


def allowed(check: str, description: str) -> bool:
    for (detector, needle), _reason in ALLOWED.items():
        if detector == check and needle in description:
            return True
    return False


def main() -> int:
    path = sys.argv[1]
    report = json.load(open(path, encoding="utf-8"))
    findings = report.get("results", {}).get("detectors", [])
    problems = []
    seen = set()
    for finding in findings:
        impact = finding.get("impact")
        if impact not in ("High", "Medium"):
            continue
        description = finding.get("description") or ""
        if not production(description):
            continue
        check = finding.get("check") or ""
        if allowed(check, description):
            seen.add((check, next(needle for (detector, needle) in ALLOWED if detector == check and needle in description)))
            continue
        first = description.splitlines()[0][:240]
        problems.append(f"{impact} {check}: {first}")

    missing = []
    for (detector, needle), reason in ALLOWED.items():
        if (detector, needle) not in seen:
            missing.append(f"{detector} {needle} ({reason})")
    if missing:
        problems.append("allowlist entry not present in this report:\n  " + "\n  ".join(missing))
    if problems:
        print("\n".join(problems), file=sys.stderr)
        return 1
    print(f"slither: {len(seen)} reviewed production findings, no new high or medium")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
