// A pipeline with a function stage reads operators and composed streams whose data comes later,
// and finished() sees their end and their error.
import { Readable, Transform, Writable, finished, pipeline } from "node:stream";
const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
const late = () => Readable.from((async function* () { for (const x of ["a", "b", "c"]) { await wait(2); yield x; } })()) as any;
const upper = () => new Transform({ transform(c, _e, cb) { cb(null, String(c).toUpperCase()); } });
const pass = async function* (s: any) { for await (const c of s) yield c; };
const run = (name: string, ...stages: any[]) => new Promise<void>((done) => {
  const out: string[] = [];
  const sink = new Writable({ write(c, _e, cb) { out.push(String(c)); setTimeout(cb, 1); } });
  (pipeline as any)(...stages, sink, (e: any) => { console.log(name, e?.message ?? "ok", out.join(), sink.destroyed); done(); });
});
await run("map into a function", late().map((x: string) => x + "1"), pass);
await run("composed into a function", late().compose(upper()), pass);
await run("function gives an operator", () => late().filter((x: string) => x !== "b"));
await run("function gives a composed stream", late(), (s: any) => s.compose(upper()));
await run("map that throws", late().map((x: string) => { if (x === "b") throw new Error("bad b"); return x; }), pass);
for (const [name, stream] of [["map", late().map((x: string) => x)], ["composed", late().compose(upper())]] as any) {
  let seen = "";
  stream.on("data", (d: any) => (seen += d));
  await new Promise<void>((done) => finished(stream, (e) => { console.log("finished", name, e?.message ?? "ok", seen); done(); }));
}
