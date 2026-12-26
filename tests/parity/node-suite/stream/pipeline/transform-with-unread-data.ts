// pipeline() from a Transform that ended with data still to read, that has `readable` turned off,
// or that is destroyed: the data arrives, or the callback gets the error, once.
import { PassThrough, Readable, Writable, pipeline } from "node:stream";
const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
const ended = () => { const t = new PassThrough(); t.write("a"); t.end("b"); return t; };
const makes: Record<string, () => any> = {
  unread: ended,
  "turned off": () => { const t: any = ended(); t.readable = false; return t; },
  destroyed: () => { const t = new PassThrough(); t.write("a"); t.on("error", () => {}); t.destroy(); return t; },
  failed: () => { const t = ended(); t.on("error", () => {}); t.destroy(new Error("own")); return t; },
};
const pass = async function* (s: any) { yield* s; };
for (const [name, make] of Object.entries(makes)) {
  for (const middle of [[], [pass]]) {
    const source = make();
    const out: string[] = []; const calls: string[] = [];
    const sink = new Writable({ write(c, _e, cb) { out.push(String(c)); setTimeout(cb, 1); } });
    (pipeline as any)(source, ...middle, sink, (e: any) => calls.push(e?.code ?? e?.message ?? "ok"));
    await wait(20);
    console.log(name, middle.length, calls.join(), out.join(), source.readable, source.destroyed, sink.destroyed);
  }
}
const last = new PassThrough(); const calls: string[] = [];
pipeline(Readable.from(["x", "y"]), last, (e: any) => calls.push(e?.code ?? "ok"));
await wait(20);
console.log("last and unread", calls.length, last.readable);
let read = ""; last.on("data", (d) => (read += d));
await wait(20);
console.log("last and read", calls.join(), read, last.readable);
