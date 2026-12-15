// The WASI event loop wakes on UDP readiness: round trips to a host-side echo
// peer (_helpers/echo_peer.py) that answers each ping 0.2 ms after it arrives
// cost no more than a native client pays for the same peer, plus 0.3 ms each.
// The delay makes the guest idle when the reply lands, so a loop that sleeps
// 1 ms per idle park instead of waiting on the socket pays that millisecond
// on every round trip. The peer measures the native cost (argv[4], ms per
// batch) on the machine that runs the guest, so a slow runner moves the limit
// with it; the best of several batches keeps a scheduling hiccup from deciding.
import * as dgram from "node:dgram";

const port = Number(process.argv[2]);
const floorMs = Number(process.argv[4]);
const WARMUP = 20;
const N = 200;
const BATCHES = 5;
const SLACK_MS = 60;
const socket = dgram.createSocket("udp4");
let got = 0;
let batchStart = 0;
let best = Infinity;
let intact = true;

function ping(i: number): void {
  const msg = Buffer.alloc(16, i & 255);
  socket.send(msg, 0, msg.length, port, "127.0.0.1");
}
socket.on("message", (msg) => {
  if (msg.length !== 16 || msg[0] !== (got & 255)) intact = false;
  got++;
  if (got >= WARMUP && (got - WARMUP) % N === 0) {
    const now = performance.now();
    if (got > WARMUP) best = Math.min(best, now - batchStart);
    batchStart = now;
  }
  if (got === WARMUP + N * BATCHES) {
    const ok = best < floorMs + SLACK_MS;
    console.log(`${N * BATCHES} round trips intact ${intact}`);
    console.log(`within the native cost plus ${SLACK_MS} ms ${ok}`);
    if (!ok) console.error(`best batch ${best.toFixed(1)} ms, native ${floorMs} ms`);
    socket.close();
    return;
  }
  ping(got);
});
socket.bind(0, "127.0.0.1", () => ping(0));
