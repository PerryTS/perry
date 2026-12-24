// The WASI event loop wakes on UDP readiness: round trips to a host-side echo
// peer (_helpers/echo_peer.py) that answers each ping 0.2 ms after it arrives
// cost no more than a native client pays for the same peer, plus 0.3 ms each
// and 6 % of the native cost, since a slow runner slows the guest's own code too.
// The delay makes the guest idle when the reply lands, so a loop that sleeps
// 1 ms per idle park instead of waiting on the socket pays that millisecond
// on every round trip. The peer measures the native cost of a batch on the
// machine that runs the guest, once after each guest batch, so a slow or loaded
// runner moves the limit with it; the best of several batches keeps a
// scheduling hiccup from deciding. Measured with peers of 60 to 590 ms a
// batch, that sleep adds 100 ms or more to each, so the limit tells it apart up to
// a native batch of about 650 ms.
import * as dgram from "node:dgram";

const port = Number(process.argv[2]);
const WARMUP = 20;
const N = 200;
const BATCHES = 5;
const SLACK_MS = 60;
const SLACK_PERCENT = 6;
const NATIVE = Buffer.from("native".padEnd(16));
const socket = dgram.createSocket("udp4");
let got = 0;
let batchStart = 0;
let best = Infinity;
let native = Infinity;
let measuring = false;
let intact = true;

function ping(i: number): void {
  const msg = Buffer.alloc(16, i & 255);
  socket.send(msg, 0, msg.length, port, "127.0.0.1");
}
function finish(): void {
  const ok = best < native * (1 + SLACK_PERCENT / 100) + SLACK_MS;
  console.log(`${N * BATCHES} round trips intact ${intact}`);
  console.log(`within the native cost plus ${SLACK_PERCENT} % and ${SLACK_MS} ms ${ok}`);
  if (!ok) console.error(`best batch ${best.toFixed(1)} ms, native ${native} ms`);
  socket.close();
}
socket.on("message", (msg) => {
  if (measuring) {
    measuring = false;
    native = Math.min(native, Number(msg.toString()));
    if (got === WARMUP + N * BATCHES) return finish();
    batchStart = performance.now();
    return ping(got);
  }
  if (msg.length !== 16 || msg[0] !== (got & 255)) intact = false;
  got++;
  if (got === WARMUP) batchStart = performance.now();
  if (got > WARMUP && (got - WARMUP) % N === 0) {
    best = Math.min(best, performance.now() - batchStart);
    measuring = true;
    socket.send(NATIVE, 0, NATIVE.length, port, "127.0.0.1");
    return;
  }
  ping(got);
});
socket.bind(0, "127.0.0.1", () => ping(0));
