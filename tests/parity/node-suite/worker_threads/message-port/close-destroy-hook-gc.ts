// parity-env: PERRY_GC_FORCE_EVACUATE=1 PERRY_GC_VERIFY_EVACUATION=1 PERRY_GC_PROTECT_FROMSPACE=1
// A port's async_hooks `destroy` runs JavaScript before its `close` listeners.
// The hook here forces a moving collection while the port and a `once` close
// listener, already removed from the port's listener list, exist only in the
// pump's own copies. Both must still be reachable and current when `close` runs.
import { MessageChannel } from "node:worker_threads";
import { createHook } from "node:async_hooks";

declare function gc(): void;

let collecting = false;
createHook({
  destroy() {
    if (collecting) return;
    collecting = true;
    const churn: Array<{ value: string }> = [];
    for (let i = 0; i < 2000; i++) churn.push({ value: "port-close-" + i });
    if (typeof gc === "function") gc();
    collecting = false;
  },
}).enable();

function closeOnce(label: string): Promise<void> {
  return new Promise((resolve) => {
    const { port1, port2 } = new MessageChannel();
    const record = { label, seen: [] as string[] };
    port1.once("close", function (this: unknown) {
      record.seen.push(this === port1 ? "this-port" : "other-this");
      console.log(record.label, record.seen.join(","));
    });
    port1.on("close", () => {
      port2.close();
      resolve();
    });
    port1.close();
  });
}

async function main(): Promise<void> {
  for (let i = 0; i < 3; i++) await closeOnce("close " + i);
  console.log("done");
}

main();
