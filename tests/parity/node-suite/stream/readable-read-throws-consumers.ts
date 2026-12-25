// A stream whose _read() throws after 0, 1 or 2 chunks never gives a consumer a complete body.
import { Readable, Duplex } from "node:stream";
import { text, json, buffer, arrayBuffer, blob } from "node:stream/consumers";
const log = (...a: any[]) => console.log(...a);
process.on("uncaughtException", (e: any) => log("uncaught", e.message));
const failing = (chunks: number) => { let n = 0; return function (this: any) { if (n++ === chunks) throw new Error("boom " + chunks); this.push("[" + n + "]"); }; };
const readable = (n: number, o = {}) => new Readable({ read: failing(n), ...o });
const duplex = (n: number) => new Duplex({ read: failing(n), write(_c, _e, cb) { cb(); } });
const all = async (reader: any) => { let s = ""; for (;;) { const { done, value } = await reader.read(); if (done) return "end after " + s; s += Buffer.from(value).toString(); } };
const forms: Record<string, (n: number) => Promise<any>> = {
  text: (n) => text(readable(n)), json: (n) => json(readable(n)), buffer: (n) => buffer(readable(n)),
  arrayBuffer: (n) => arrayBuffer(readable(n)), blob: (n) => blob(readable(n)),
  "text(duplex)": (n) => text(duplex(n)),
  "toWeb reader": (n) => all(Readable.toWeb(readable(n)).getReader()),
  "Response(toWeb).text()": (n) => new Response(Readable.toWeb(readable(n)) as any).text(),
  "toArray": (n) => readable(n).toArray(),
  "text, object mode": (n) => text(readable(n, { objectMode: true })),
};
for (const [name, form] of Object.entries(forms)) for (const n of [0, 1, 2]) {
  try { log(name, n, "resolved", String(await form(n))); } catch (e: any) { log(name, n, "rejected", e.message); }
}
// autoDestroy: false: read() is not called again once the stream has failed.
for (const [name, read] of Object.entries({ "push, then throw": function (this: any) { this.push("a"); throw new Error("after push"); }, "throw": () => { throw new Error("at once"); } })) {
  let calls = 0, errors = 0;
  const r: any = new Readable({ autoDestroy: false, read(this: any) { calls++; (read as any).call(this); } });
  r.on("error", () => errors++); r.on("data", (d: any) => log("  data", String(d)));
  await new Promise((done) => setTimeout(done, 20));
  log(name, calls, errors, r.destroyed, r.errored?.message);
}
const d = new Readable({ read(this: any) { this.destroy(new Error("first")); throw new Error("second"); } });
d.on("error", (e: any) => log("destroy, then throw", e.message)); d.resume();
