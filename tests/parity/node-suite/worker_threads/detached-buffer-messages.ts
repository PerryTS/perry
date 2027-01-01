// A detached ArrayBuffer in the transfer list, and in the value.
import { MessageChannel } from "node:worker_threads";
const run = (n: string, f: () => any) => { try { f(); console.log(n, "no error"); } catch (e: any) { console.log(n, e.name + ": " + e.message, e.code); } };
const b = new ArrayBuffer(1); structuredClone(b, { transfer: [b] });
const c = new ArrayBuffer(1);
const { port1 } = new MessageChannel();
run("post list", () => port1.postMessage(1, [b])); run("post value", () => port1.postMessage(b)); run("post both", () => port1.postMessage(b, [b]));
run("list", () => structuredClone(1, { transfer: [b] })); run("both", () => structuredClone(b, { transfer: [b] }));
run("value", () => structuredClone(b)); run("nested", () => structuredClone({ b })); run("other", () => structuredClone(b, { transfer: [c] }));
run("second", () => structuredClone(1, { transfer: [c, b] })); console.log(c.byteLength);
port1.close();
