// push() of a chunk behind push(null) is ERR_STREAM_PUSH_AFTER_EOF.
import { Readable, Transform, Duplex, PassThrough } from "node:stream";
const wait = (n: number) => new Promise((r) => setTimeout(r, n));
function watch(s: any, l: string[]) { for (const e of ["end", "close", "finish"]) s.on(e, () => l.push(e)); s.on("error", (e: any) => l.push(`${e.name} ${e.code} ${e.message}`)); return s; }
async function c(name: string, f: (l: string[]) => any) { const l: string[] = []; const s = f(l); await wait(20); console.log(name + ":", l.join(), s?.destroyed, s?.errored?.code); }
await c("push after null", (l) => { const r = watch(new Readable({ read() {} }), l); r.push("a"); r.push(null); l.push("" + r.push("b")); return r; });
await c("empty chunk", (l) => { const r = watch(new Readable({ read() {} }), l); r.push(null); l.push("" + r.push("")); l.push("" + r.push(Buffer.alloc(0))); return r; });
await c("object empty", (l) => { const r = watch(new Readable({ objectMode: true, read() {} }), l); r.push(null); l.push("" + r.push("")); return r; });
await c("null twice", (l) => { const r = watch(new Readable({ read() {} }), l); r.push(null); l.push("" + r.push(null)); return r; });
await c("undefined", (l) => { const r = watch(new Readable({ read() {} }), l); r.push(null); l.push("" + r.push(undefined)); return r; });
await c("after end", (l) => { const r = watch(new Readable({ read() {}, autoDestroy: false }), l); r.resume(); r.push(null); r.on("end", () => { l.push("" + r.push("x")); }); return r; });
await c("no autoDestroy", (l) => { const r = watch(new Readable({ read() {}, autoDestroy: false }), l); r.push(null); r.push("b"); return r; });
await c("no autoDestroy, two pushes", (l) => { const r = watch(new Readable({ read() {}, autoDestroy: false }), l); r.push(null); r.push("b"); r.push("c"); return r; });
await c("destroyed", (l) => { const r = watch(new Readable({ read() {} }), l); r.push(null); r.destroy(); l.push("" + r.push("b")); return r; });
await c("duplex ended writable", (l) => { const d = watch(new Duplex({ read() {}, write(_c, _e, cb) { cb(); } }), l); d.end("x"); l.push("" + d.push("b")); d.on("data", (x: any) => l.push("" + x)); setTimeout(() => { l.push("" + d.push("c")); d.push(null); }, 5); return d; });
await c("transform callback after null", (l) => { const t = watch(new Transform({ transform(c, _e, cb) { this.push(null); cb(null, c); } }), l); t.resume(); t.write("a"); return t; });
await c("transform null in flush", (l) => { const t = watch(new Transform({ transform(c, _e, cb) { cb(null, c); }, flush(cb) { this.push(null); cb(); } }), l); t.on("data", (d) => l.push("" + d)); t.end("x"); return t; });
await c("transform one then end", (l) => { const t = watch(new Transform({ transform(c, _e, cb) { this.push(c); this.push(null); cb(); } }), l); t.on("data", (d) => l.push("" + d)); t.end("x"); return t; });
await c("pass", (l) => { const p = watch(new PassThrough(), l); p.push(null); p.write("a"); p.resume(); return p; });
