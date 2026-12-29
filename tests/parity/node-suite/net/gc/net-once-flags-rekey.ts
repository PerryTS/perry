// parity-gc: stress
// Census follow-up (gc_runtime_root_holders ffi/ext coverage): perry-ext-net's
// `once_flags()` side table keys once-listener membership by the closure's
// ADDRESS BITS (statics::once_flags(), lib.rs). The canonical copy in
// `listeners()` is scanned, so the closure lives and keeps its address. A
// closure that dies must leave the set: a later one at the same address would
// count as "once". Two 'data' events are separated CAUSALLY (client acks the
// first before the server sends the second) so GC pauses cannot coalesce
// them, and the once-handler churns the heap, so a stress run collects between
// registration and each fire. Node counts 1.
import * as net from "node:net";

function churn(): number {
  let keep: Array<{ i: number; s: string }> = [];
  for (let i = 0; i < 30000; i++) {
    keep.push({ i, s: "pad-" + i });
    if (keep.length > 64) keep = [];
  }
  return keep.length;
}

let onceFires = 0;
let dataEvents = 0;

const server = net.createServer((sock) => {
  let responded = false;
  sock.write("first");
  sock.on("data", () => {
    if (responded) return;
    responded = true;
    sock.write("second");
    setTimeout(() => {
      sock.end();
    }, 30);
  });
});

server.listen(0, "127.0.0.1", () => {
  const addr = server.address() as net.AddressInfo;
  const client = net.connect(addr.port, "127.0.0.1");
  client.once("data", () => {
    onceFires++;
    churn();
    client.write("go");
  });
  client.on("data", () => {
    dataEvents++;
  });
  client.on("close", () => {
    console.log("once fired:", onceFires, "of", dataEvents, "events");
    server.close();
  });
  churn();
});
