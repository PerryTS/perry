// An HTTP/2 client stream is a member of pipeline(), and finished() knows it.
import http2 from "node:http2";
import { pipeline, finished, Readable, Writable } from "node:stream";
import * as sp from "node:stream/promises";
const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
const src = () => Readable.from([Buffer.from("abc"), Buffer.from("def")]);
const code = (e: any) => (e ? e.code ?? e.message : "ok");
const collect = (out: string[]) => new Writable({ write(c, _e, cb) { out.push(String(c)); cb(); } });
async function step(name: string, f: (log: (x: string) => void) => Promise<any> | any) {
  const l: string[] = [];
  try { await f((x) => l.push(x)); } catch (e: any) { l.push("throws " + code(e)); }
  console.log(name + ":", l.join(" | "));
}
const until = (arm: (done: () => void) => void, ms = 5000) =>
  new Promise<void>((r) => { const t = setTimeout(r, ms); arm(() => { clearTimeout(t); r(); }); });
const h2 = http2.createServer((q: any, r: any) => { let n = 0; q.on("data", (d: any) => (n += d.length)); q.on("end", () => r.end("got" + n)); });
await new Promise<void>((r) => h2.listen(0, "127.0.0.1", r)); const hp = (h2.address() as any).port;
const c2 = http2.connect("http://127.0.0.1:" + hp);
await step("h2 client sink", (log) => until((done) => { const r = c2.request({ ":method": "POST" }); const o: string[] = []; r.on("data", (d: any) => o.push(String(d))); r.on("end", () => log(o.join(""))); r.on("close", done); pipeline(src(), r, (e) => log("cb " + code(e))); }));
await step("h2 client both", (log) => until((done) => { const r = c2.request({ ":method": "POST" }); const o: string[] = []; pipeline(src(), r, collect(o), (e) => { log("cb " + code(e) + " " + o.join("")); done(); }); }));
await step("h2 finished", (log) => until((done) => { const r = c2.request({ ":method": "POST" }); finished(r, (e) => { log("cb " + code(e)); done(); }); r.resume(); r.end("x"); }));
await step("h2 finished promise", async (log) => { const r = c2.request({ ":method": "POST" }); r.resume(); r.end("x"); await sp.finished(r); log("ok"); await wait(20); await sp.finished(r); log("again"); });
c2.close();
h2.close();
process.exit(0);
