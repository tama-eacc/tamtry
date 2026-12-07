/// <reference lib="webworker" />

import { grindTagcCandidate, isTagcAddress } from "@/lib/tagc";

const scope = self as DedicatedWorkerGlobalScope;
let stop = false;

scope.onmessage = (event: MessageEvent<string>) => {
  if (event.data === "stop") stop = true;
};

async function grind(): Promise<void> {
  let tried = 0;
  while (!stop) {
    for (let i = 0; i < 250 && !stop; i += 1) {
      const candidate = grindTagcCandidate();
      tried += 1;
      if (isTagcAddress(candidate.address)) {
        const seed = candidate.seed;
        scope.postMessage({ type: "found", address: candidate.address, tried, seed }, [seed.buffer]);
        return;
      }
      candidate.seed.fill(0);
    }
    scope.postMessage({ type: "progress", tried });
    await new Promise((resolve) => setTimeout(resolve, 0));
  }
}

void grind();
