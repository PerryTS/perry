import { markAsUntransferable, isMarkedAsUntransferable, MessageChannel } from "node:worker_threads";
const a = Buffer.from("hi");
const b = Buffer.from("there");
console.log(a.buffer === b.buffer, a.buffer.byteLength, isMarkedAsUntransferable(a.buffer));
for (const [name, f] of [
  ["structuredClone", () => structuredClone(a.buffer, { transfer: [a.buffer] })],
  ["postMessage", () => { const { port1, port2 } = new MessageChannel(); try { port1.postMessage(a, [a.buffer]); } finally { port1.close(); port2.close(); } }],
  ["transfer", () => a.buffer.transfer()],
  ["transfer0", () => a.buffer.transfer(0)],
  ["fixed", () => a.buffer.transferToFixedLength()],
] as const) {
  try { f(); console.log(name, "transferred"); } catch (e: any) { console.log(name, "refused:", e.name, e.message); }
}
console.log(b.length, JSON.stringify(b.toString()), a.buffer.detached);
const u = new ArrayBuffer(8);
markAsUntransferable(u);
try { u.transfer(); console.log("marked transferred"); } catch (e: any) { console.log("marked refused:", e.name, e.message); }
try { structuredClone(u, { transfer: [u] }); console.log("marked sc transferred"); } catch (e: any) { console.log("marked sc refused:", e.name, e.message); }
const n = new ArrayBuffer(8); n.transfer(); console.log("plain", n.detached);
