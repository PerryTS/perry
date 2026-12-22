// The WASI event loop wakes on TCP readiness: round trips to a host-side echo
// peer (_helpers/echo_peer.py) that answers each ping 0.2 ms after it arrives
// cost no more than a native client pays for the same peer, plus 0.3 ms each.
// The delay makes the guest idle when the reply lands, so a loop that sleeps
// 1 ms per idle park instead of waiting on the socket pays that millisecond
// on every round trip. The peer measures the native cost of a batch on the
// machine that runs the guest, once after each guest batch, so a slow or loaded
// runner moves the limit with it; the best of several batches keeps a
// scheduling hiccup from deciding.
import * as net from "node:net";

const port = Number(process.argv[3]);
const WARMUP = 20;
const N = 200;
const BATCHES = 5;
const SLACK_MS = 60;
const NATIVE = Buffer.from("native".padEnd(16));
let got = 0;
let batchStart = 0;
let best = Infinity;
let native = Infinity;
let measuring = false;
let pending = 0;
let intact = true;

const client = net.createConnection(port, "127.0.0.1", () => {
  client.setNoDelay(true);
  ping();
});
function ping(): void {
  client.write(Buffer.alloc(16, got & 255));
}
function finish(): void {
  const ok = best < native + SLACK_MS;
  console.log(`${N * BATCHES} round trips intact ${intact}`);
  console.log(`within the native cost plus ${SLACK_MS} ms ${ok}`);
  if (!ok) console.error(`best batch ${best.toFixed(1)} ms, native ${native} ms`);
  client.end();
}
let nativeText = "";
client.on("data", (data) => {
  for (let k = 0; k < data.length; k++) {
    if (measuring) nativeText += String.fromCharCode(data[k]);
    else if (data[k] !== (got & 255)) intact = false;
    if (++pending < 16) continue;
    pending = 0;
    if (measuring) {
      measuring = false;
      native = Math.min(native, Number(nativeText));
      nativeText = "";
      if (got === WARMUP + N * BATCHES) return finish();
      batchStart = performance.now();
      ping();
      continue;
    }
    got++;
    if (got === WARMUP) batchStart = performance.now();
    if (got > WARMUP && (got - WARMUP) % N === 0) {
      best = Math.min(best, performance.now() - batchStart);
      measuring = true;
      client.write(NATIVE);
      continue;
    }
    ping();
  }
});
