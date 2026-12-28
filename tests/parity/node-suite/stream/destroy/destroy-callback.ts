// When and with what the callbacks of destroy, end and write run, on every stream class.
import { Readable, Writable, Duplex, Transform, PassThrough } from "node:stream";
const log: string[] = [];
const L = (s: string) => log.push(s);
const show = (a: any[]) => a.length + ":" + a.map((x) => (x instanceof Error ? (x as any).code ?? x.message : String(x))).join(",");
const wait = (n = 30) => new Promise<void>((r) => setTimeout(r, n));
const mk: Record<string, () => any> = {
  readable: () => new Readable({ read() {} }),
  writable: () => new Writable({ write(c, e, cb) { cb(); } }),
  duplex: () => new Duplex({ read() {}, write(c, e, cb) { cb(); } }),
  transform: () => new Transform({ transform(c, e, cb) { cb(null, c); } }),
  pass: () => new PassThrough(),
};
async function run(name: string, f: () => void) {
  log.length = 0;
  try { f(); } catch (e: any) { L("throw " + (e.code ?? e.message)); }
  await wait();
  console.log(name, "|", log.join(" > "));
}
for (const k of Object.keys(mk)) {
  const ev = (s: any) => { s.on("error", (e: any) => L("error " + e.message)); s.on("close", () => L("close")); return s; };
  await run(k + " destroy(err,cb)", () => { const s = ev(mk[k]()); s.destroy(new Error("x"), (...a: any[]) => L("cb " + show(a))); process.nextTick(() => L("tick")); L("sync"); });
  await run(k + " destroy(null,cb)", () => { const s = ev(mk[k]()); const r = s.destroy(null, (...a: any[]) => L("cb " + show(a))); L("ret " + (r === s)); });
  await run(k + " destroy(undefined,cb)", () => { const s = ev(mk[k]()); s.destroy(undefined, (...a: any[]) => L("cb " + show(a))); });
  await run(k + " destroy twice", () => { const s = ev(mk[k]()); s.destroy(null, (...a: any[]) => L("cb1 " + show(a))); s.destroy(new Error("second"), (...a: any[]) => L("cb2 " + show(a))); });
  await run(k + " destroy after destroyed", () => { const s = ev(mk[k]()); s.destroy(); setTimeout(() => s.destroy(new Error("late"), (...a: any[]) => L("cb " + show(a))), 5); });
  await run(k + " destroy(cb)", () => { const s = ev(mk[k]()); s.destroy((...a: any[]) => L("cb " + show(a))); });
  await run(k + " own _destroy async", () => { const s = ev(mk[k]()); s._destroy = (e: any, cb: any) => { L("_destroy " + (e && e.message)); setTimeout(() => cb(new Error("own")), 3); }; s.destroy(new Error("in"), (...a: any[]) => L("cb " + show(a))); });
  await run(k + " _destroy cb twice", () => { const s = ev(mk[k]()); s._destroy = (e: any, cb: any) => { cb(e); cb(new Error("again")); }; s.destroy(null, (...a: any[]) => L("cb " + show(a))); });
  await run(k + " _destroy throws", () => { const s = ev(mk[k]()); s._destroy = () => { throw new Error("thrown"); }; s.destroy(null, (...a: any[]) => L("cb " + show(a))); });
  if (k !== "readable") {
    await run(k + " end(cb) destroy", () => { const s = ev(mk[k]()); s.end((...a: any[]) => L("end " + show(a))); s.destroy(null, (...a: any[]) => L("cb " + show(a))); });
    await run(k + " end(x,enc,cb)", () => { const s = ev(mk[k]()); s.end("x", "utf8", (...a: any[]) => L("end " + show(a))); });
    await run(k + " end twice", () => { const s = ev(mk[k]()); s.end("x", (...a: any[]) => L("e1 " + show(a))); s.end((...a: any[]) => L("e2 " + show(a))); setTimeout(() => s.end((...a: any[]) => L("e3 " + show(a))), 5); });
    await run(k + " write destroy", () => { const s = ev(mk[k]()); s.write("a", (...a: any[]) => L("w1 " + show(a))); s.write("b", (...a: any[]) => L("w2 " + show(a))); s.destroy(new Error("x"), (...a: any[]) => L("cb " + show(a))); });
    await run(k + " write after end", () => { const s = ev(mk[k]()); s.end(); s.write("a", (...a: any[]) => L("w " + show(a))); });
    await run(k + " write after destroy", () => { const s = ev(mk[k]()); s.destroy(); s.write("a", (...a: any[]) => L("w " + show(a))); s.end((...a: any[]) => L("e " + show(a))); });
    await run(k + " slow writes destroy", () => { const s = ev(new Writable({ write(c, e, cb) { setTimeout(cb, 5); } })); s.write("a", (...a: any[]) => L("w1 " + show(a))); s.write("b", (...a: any[]) => L("w2 " + show(a))); s.end("c", (...a: any[]) => L("e " + show(a))); s.destroy(null, (...a: any[]) => L("cb " + show(a))); });
  }
}
// options
await run("option destroy", () => { const s = new Readable({ read() {}, destroy(e, cb) { L("opt"); cb(e); } }); s.on("error", (e) => L("error " + e.message)); s.on("close", () => L("close")); s.destroy(new Error("x"), ((...a: any[]) => L("cb " + show(a))) as any); });
await run("autoDestroy option", () => { const s = new Writable({ write(c, e, cb) { cb(); }, destroy(e, cb) { L("opt"); cb(e); } }); s.on("close", () => L("close")); s.end("x", () => L("end")); });
class R extends Readable { _read() {} _destroy(e: any, cb: any) { L("sub"); super._destroy(e, cb); } }
await run("subclass", () => { const s = new R(); s.on("error", (e) => L("error " + e.message)); s.on("close", () => L("close")); (s as any).destroy(new Error("x"), (...a: any[]) => L("cb " + show(a))); });
