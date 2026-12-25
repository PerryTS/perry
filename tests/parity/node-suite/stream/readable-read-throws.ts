// An error thrown by a stream's _read() destroys the stream with it: it is the
// stream's 'error' event, never an exception of whoever read.
import { Readable, Duplex, Transform, Writable, pipeline } from "node:stream"; import { once } from "node:events";
const log = (...a: any[]) => console.log(...a); const wait = () => new Promise((r) => setTimeout(r, 20));
process.on("uncaughtException", (e: any) => log("  uncaught", e.message));
const watch = (n: string, r: any, on = true) => { log(n); if (on) r.on("error", (e: any) => log("  error", e.message ?? e, r.destroyed)); r.on("close", () => log("  close", r.destroyed, r.errored?.message ?? r.errored)); r.on("end", () => log("  end")); return r; };
const bad = (at = 1) => { let n = 0; return function (this: any) { if (++n === at) throw new Error("read " + n); this.push("c" + n); }; };
const cases: Record<string, () => any> = {
  "resume": () => watch("resume", new Readable({ read: bad() })).resume(),
  "no error listener": () => watch("no error listener", new Readable({ read: bad() }), false).resume(),
  "second read": () => watch("second read", new Readable({ read: bad(2) })).on("data", (d: any) => log("  data", String(d))),
  "read() returns": () => { const r = watch("read() returns", new Readable({ read: bad() })); try { log("  returned", r.read()); } catch (e: any) { log("  thrown to caller", e.message); } },
  "subclass": () => { class R extends Readable { _read() { throw new Error("in _read"); } } watch("subclass", new R()).resume(); },
  "assigned _read": () => { const r = watch("assigned _read", new Readable()); (r as any)._read = () => { throw new Error("assigned"); }; r.resume(); },
  "duplex": () => watch("duplex", new Duplex({ read: bad(), write(_c, _e, cb) { cb(); } })).resume(),
  "autoDestroy false": () => watch("autoDestroy false", new Readable({ autoDestroy: false, read: bad() })).resume(),
  "throws a string": () => watch("throws a string", new Readable({ read() { throw "text"; } })).resume(),
  "readable event": () => watch("readable event", new Readable({ read: bad() })).on("readable", () => log("  readable")),
  "pipeline": () => { log("pipeline"); pipeline(new Readable({ read: bad(2) }), new Writable({ write(c, _e, cb) { log("  write", String(c)); cb(); } }), (e: any) => log("  done", e?.message)); },
  "for await": async () => { log("for await"); try { for await (const _ of new Readable({ read: bad() })); } catch (e: any) { log("  caught", e.message); } },
  "transform": () => { const t = watch("transform", new Transform({ transform() { throw new Error("in transform"); } })); try { t.write("x"); } catch (e: any) { log("  thrown to caller", e.message); } },
  "write": () => { const w = watch("write", new Writable({ write() { throw new Error("in write"); } })); try { w.write("x"); } catch (e: any) { log("  thrown to caller", e.message); } },
};
for (const f of Object.values(cases)) { await f(); await wait(); }
