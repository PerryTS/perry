// A response is the sink of a pipeline(), and both forms of finished() know it.
import http from "node:http"; import { pipeline, finished, Readable, PassThrough } from "node:stream"; import * as sp from "node:stream/promises"; 
const code = (e: any) => (e ? e.code ?? e.message : "ok"); const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
const s = http.createServer(async (q, r: any) => { const l = (x: string) => console.log(q.url, x); const src = () => Readable.from(["abc", "def"]); q.resume();
 for (const e of ["pipe", "unpipe"]) r.on(e, () => l(e));
 try { switch (q.url) {
  case "/fin": finished(r, (e: any) => l("cb " + code(e))); r.end("x"); break;
  case "/finp": r.end("x"); await sp.finished(r); l("ok"); await wait(20); await sp.finished(r); l("again"); finished(r, (e: any) => l("cb " + code(e))); break;
  case "/fail": r.write("x"); pipeline(new Readable({ read() { this.destroy(new Error("bad")); } }), r, (e: any) => l("cb " + code(e) + " " + r.destroyed)); break;
  case "/failmid": { let n = 0; pipeline(new Readable({ read() { if (n++) this.destroy(new Error("bad")); else this.push("x"); } }), r, (e: any) => l("cb " + code(e) + " " + r.destroyed)); break; }
  case "/gen": pipeline(async function* () { yield "abc"; await wait(2); yield "def"; }, r, (e: any) => l("cb " + code(e))); break;
  case "/fn": pipeline(src(), async function* (s: any) { for await (const c of s) { await wait(1); yield c.toUpperCase(); } }, r, (e: any) => l("cb " + code(e))); break;
  case "/genthrow": r.write("x"); pipeline(async function* () { yield "abc"; throw new Error("gen"); }, r, (e: any) => l("cb " + code(e) + " " + r.destroyed)); break;
  case "/arr": pipeline(["abc", "def"], r, (e: any) => l("cb " + code(e))); break;
  case "/noend": await (sp.pipeline as any)(src(), r, { end: false }); l("done ended " + r.writableEnded); r.end("!"); break;
  case "/sig": { const c = new AbortController(); setTimeout(() => c.abort(), 10); r.write("x"); await sp.pipeline(new Readable({ read() {} }), r, { signal: c.signal }).catch((e) => l("cb " + (e ? "fails" : "ok") + " " + r.destroyed)); break; }
  case "/ended": r.end("x"); await wait(10); try { pipeline(src(), r, (e: any) => l("cb " + code(e))); } catch (e) { l("throws " + code(e)); } break;
  case "/big": { let n = 0; pipeline(new Readable({ read() { this.push(n++ < 200 ? Buffer.alloc(20000, 97) : null); } }), new PassThrough(), r, (e: any) => l("cb " + code(e))); break; }
  case "/gone": { const src2 = new Readable({ read() {} }); src2.push("x"); pipeline(src2, r, (e: any) => l("cb " + code(e) + " " + src2.destroyed)); break; }
 } } catch (e) { l("throws " + code(e)); if (!r.writableEnded) r.end("err"); } });
s.listen(0, "127.0.0.1", async () => { const base = `http://127.0.0.1:${(s.address() as any).port}`;
 for (const p of ["/fin", "/finp", "/fail", "/failmid", "/gen", "/fn", "/genthrow", "/arr", "/noend", "/sig", "/ended", "/big"]) { let t; try { t = await (await fetch(base + p, { signal: AbortSignal.timeout(1500) })).text(); if (t.length > 100) t = String(t.length); } catch (e: any) { t = "failed " + (e.name === "TimeoutError" ? "timeout" : ""); } await wait(60); console.log(p, "->", t); }
 const q = http.get(base + "/gone", (res) => { res.on("error", () => {}); res.destroy(); }); q.on("error", () => {}); await wait(100); process.exit(0); });
