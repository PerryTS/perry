// With an encoding, an empty chunk is still a chunk in object mode.
import { Readable, PassThrough, Writable } from "node:stream";
import { setImmediate as si } from "node:timers/promises";
const er = (e: any) => (e ? `${e.name}:${e.code}:${e.message}` : String(e));
const t = (n: string, f: () => any) => { try { console.log(n, f()); } catch (e: any) { console.log(n, "THROWS", er(e)); } };
function gen(log: string[]) { let i = 0; return { [Symbol.asyncIterator]() { return this; }, async next() { return { value: "v" + i, done: i++ > 5 }; }, async return() { log.push("return"); return { done: true, value: undefined }; } }; }
(async () => {
  for (const encoding of [undefined, "utf8", "hex"]) for (const objectMode of [true, false]) {
    const r = new Readable({ objectMode, encoding: encoding as any, read() {} }); const got: any[] = []; r.on("data", (d) => got.push(typeof d === "string" ? "s" + d : Buffer.isBuffer(d) ? "b" + d.toString("latin1") : d));
    r.push(""); r.push("a"); r.push(Buffer.alloc(0)); r.push(Buffer.from("b")); await si(); r.push(""); r.unshift(""); await si(); r.push(Buffer.alloc(0)); r.push(null); await new Promise((d) => r.on("end", d)); console.log("empty", encoding, objectMode, JSON.stringify(got));
  }
})();
