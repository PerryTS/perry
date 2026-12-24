// A stream with `_writev` and no `_write` takes a single chunk through
// `_writev` too: node's own `_write` hands it over as a list of one.
import { Duplex, Writable } from "node:stream";

const show = (chunks: any[]) => chunks.map((c) => `${Buffer.isBuffer(c.chunk) ? "buffer" : typeof c.chunk}:${String(c.chunk)}:${c.encoding}`).join(",");
const finished = (w: Writable) => new Promise<void>((resolve) => { w.on("error", (e: any) => console.log("error", e.code ?? e.message)); w.on("close", () => { console.log("closed", w.writableFinished); resolve(); }); });

const option = new Writable({ writev(chunks, cb) { console.log("option", this === option, show(chunks)); cb(); } });
option.write("a", (e) => console.log("callback", e));
option.end();
await finished(option);

const strings = new Writable({ decodeStrings: false, writev(chunks, cb) { console.log("strings", show(chunks)); setImmediate(cb); } });
strings.write("61", "hex");
strings.write("b");
strings.write("c");
strings.end(Buffer.from("d"));
await finished(strings);

class Sub extends Writable {
  _writev(chunks: any[], cb: (e?: Error | null) => void) { console.log("subclass", show(chunks)); cb(); }
}
const sub = new Sub();
sub.end("e");
await finished(sub);

const objects = new Writable({ objectMode: true, writev(chunks, cb) { console.log("objects", JSON.stringify(chunks)); cb(); } });
objects.write({ n: 1 });
objects.end();
await finished(objects);

const duplex = new Duplex({ read() { this.push(null); }, writev(chunks, cb) { console.log("duplex", show(chunks)); cb(); } });
duplex.resume();
duplex.end("f");
await finished(duplex);

const failing = new Writable({ writev(_chunks, cb) { cb(new Error("no space")); } });
failing.write("g", (e) => console.log("callback", e?.message));
await finished(failing);

const both = new Writable({ write(chunk, _e, cb) { console.log("write", String(chunk)); cb(); }, writev(chunks, cb) { console.log("writev", chunks.length); cb(); } });
both.write("h");
both.end();
await finished(both);

const later: any = new Writable();
later._writev = (chunks: any[], cb: () => void) => { console.log("assigned", show(chunks)); cb(); };
later.end("i");
await finished(later);

const none = new Writable();
try { none.write("j"); } catch (e: any) { console.log(e.code, e.message); }
