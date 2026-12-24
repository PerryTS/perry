// destroy() gives the error to the writes that never started and to a pending
// end(), after the write in flight; and write() checks its arguments first.
import { Writable, PassThrough, Transform, Duplex, finished } from "node:stream";
const log = (...a: any[]) => console.log(...a);
const tag = (n: string) => (e?: any) => log(n, "cb", e?.code ?? e?.message ?? e);
const tick = (n = 20) => new Promise((r) => setTimeout(r, n));
const slow = (o: any = {}) => new Writable({ write(c, _e, cb) { setTimeout(cb, 1); }, ...o });
const watch = (n: string, s: any) => { for (const e of ["error", "finish", "close"]) s.on(e, (x: any) => log(n, e, x?.code ?? x?.message ?? "")); return s; };
(async () => {
  let s: any = watch("pending end", slow()); s.write("a", tag("a")); s.end("b", tag("end")); s.write("c", tag("c")); await tick();
  s = watch("end in flight", slow()); s.end("b", tag("end2")); s.write("c", tag("c2")); await tick();
  s = watch("buffered", slow()); s.write("a", tag("a3")); s.write("b", tag("b3")); s.write("c", tag("c3")); s.destroy(new Error("boom")); log("errored", s.errored?.message); await tick();
  s = watch("buffered no error", slow()); s.write("a", tag("a4")); s.write("b", tag("b4")); s.end(tag("end4")); s.destroy(); await tick();
  s = watch("corked", slow()); s.cork(); s.write("a", tag("a5")); s.write("b", tag("b5")); s.destroy(new Error("cork")); await tick();
  s = watch("write fails", new Writable({ write(c, _e, cb) { setTimeout(cb, 1, new Error("sink")); } })); s.write("a", tag("a6")); s.write("b", tag("b6")); s.end(tag("end6")); await tick();
  s = watch("end then destroy", slow()); s.end(tag("end7")); s.destroy(new Error("why")); await tick();
  s = watch("destroy callback", slow({ destroy(e: any, cb: any) { setTimeout(cb, 1, e); } })); s.write("a", tag("a8")); s.write("b", tag("b8")); s.destroy(new Error("late")); await tick();
  s = watch("transform", new Transform({ transform(c, _e, cb) { setTimeout(cb, 1, null, c); }, flush(cb) { log("flush"); cb(); } })); s.write("a", tag("a9")); s.end("b", tag("end9")); s.write("c", tag("c9")); await tick();
  // Nobody reads it, so its close is not looked at.
  s = new PassThrough(); s.on("error", (e: any) => log("passthrough", "error", e.code)); s.end(); await null; s.write("x", tag("x10")); await tick();
  s = watch("passthrough read", new PassThrough()); s.resume(); s.end("q"); await tick(); s.write("x", tag("x11")); await tick();
  s = slow(); finished(s, (e) => log("finished", (e as any)?.code)); s.end(); s.write("z"); await tick();
  s = slow(); finished(s, (e) => log("finished destroy", (e as any)?.message)); s.destroy(new Error("d")); await tick();
  for (const [n, f] of [["number", (w: any) => w.write(5)], ["object", (w: any) => w.write({})], ["encoding", (w: any) => w.write("a", "nope")], ["undefined", (w: any) => w.write(undefined)], ["null", (w: any) => w.write(null)], ["encoding first", (w: any) => w.write(5, "nope")]] as const) {
    for (const ended of [false, true]) { const w: any = slow(); w.on("error", () => {}); if (ended) w.end(); try { log(n, ended, f(w)); } catch (e: any) { log(n, ended, e.code); } }
  }
  s = watch("object mode", slow({ objectMode: true })); s.end(); s.write(5, tag("o")); await tick();
  s = watch("throwing cb order", slow()); s.write("a"); s.write("b", tag("b12")); s.end("c", tag("end12")); s.destroy(new Error("x12")); s.destroy(new Error("again")); await tick();
  s = new Writable({ write(_c, _e, cb) { cb(new Error("sink")); } }); finished(s, (e) => log("finished sink", (e as any)?.message)); s.write("z"); await tick();
  s = new Writable({ write(_c, _e, cb) { cb(); } }); finished(s, { readable: false }, (e) => log("finished writable", (e as any)?.message)); s.destroy(new Error("w")); await tick();
  for (const o of [{}, { decodeStrings: false }, { objectMode: true }]) for (const [n, c] of [["str", "a"], ["buf", Buffer.from("a")], ["obj", {}]] as const) for (const e of ["buffer", "nope", 5, "UTF-8", "", null] as any[]) { const w: any = new Writable({ ...o, write(_c, _x, cb) { cb(); } }); w.on("error", () => {}); let r: any; try { r = w.write(c, e); } catch (x: any) { r = x.code; } if (r !== true) console.log(JSON.stringify(o), n, JSON.stringify(e), r); }
})();
