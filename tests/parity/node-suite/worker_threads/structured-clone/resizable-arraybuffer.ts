import { MessageChannel, receiveMessageOnPort } from "node:worker_threads";

const { port1, port2 } = new MessageChannel();
const buffer = new ArrayBuffer(4, { maxByteLength: 16 });
const bytes = new Uint8Array(buffer);
bytes[0] = 42;
const graph = {
  bytes,
  buffer,
  fixed: new Uint8Array(buffer, 0, 4),
  empty: new Uint8Array(buffer, 0, 0),
  words: new Uint16Array(buffer, 2),
  data: new DataView(buffer, 1),
};

function check({ bytes, buffer, fixed, empty, words, data }: typeof graph) {
  console.log(buffer.resizable, buffer.maxByteLength, buffer.byteLength, bytes.buffer === buffer, bytes[0]);
  if (!buffer.resizable) return;
  buffer.resize(9);
  console.log(bytes.length, fixed.length, empty.length, words.length, data.byteLength, bytes[8]);
}

check(structuredClone(graph));
console.log("source", buffer.byteLength);
// Copies use the first snapshot; transfers use the size after the getter.
const growing = { buffer, get tail() { buffer.resize(8); return new DataView(buffer, 6); } };
try {
  structuredClone(growing);
} catch (e: any) {
  console.log("copy", e.name, buffer.detached);
}
buffer.resize(4);
port1.postMessage(graph, [buffer]);
console.log("detached", buffer.detached, bytes.length);
check(receiveMessageOnPort(port2)!.message);

// A view can be out of bounds when written or become so before transfer.
const peer = new MessageChannel();
for (const when of ["before", "during", "tracking", "async"]) {
  const b = new ArrayBuffer(4, { maxByteLength: 4 });
  const view = when === "tracking" ? new Uint8Array(b) : new Uint8Array(b, 0, 4);
  if (when === "before") b.resize(0);
  const value = { view, get size() { b.resize(0); return b.byteLength; } };
  if (when === "async") {
    peer.port1.postMessage("in transit");
    peer.port2.postMessage("queued");
    port1.postMessage({ value, port: peer.port2 }, [b, peer.port2]);
    console.log("peer", receiveMessageOnPort(peer.port1)?.message);
    continue;
  }
  try {
    const moved = structuredClone(value, { transfer: [b] });
    console.log(when, moved.view.length, moved.view.buffer.maxByteLength, moved.view.buffer.resizable);
  } catch (e: any) {
    console.log(when, e.name, e.message, b.detached);
  }
}

// The queued transfer keeps the peer open until the failed read.
peer.port1.on("close", () => console.log("peer closed"));
peer.port1.ref();
port2.onmessageerror = (e) => console.log(e.type, e.data.name, e.ports.length);
port2.on("messageerror", (e) => {
  console.log("async", e.name, e.message, port2.hasRef());
  try {
    structuredClone(peer.port2, { transfer: [peer.port2] });
  } catch (error: any) {
    console.log("retransfer", error.name);
  }
  port2.once("message", (value) => {
    console.log("next", value);
    port1.close();
    port2.close();
  });
});
port2.ref();
port1.postMessage("ok");
setImmediate(() => port2.start());
