// Duplex.from ends and closes when its source does, whatever the source is.
import { Duplex, PassThrough, Readable, Writable } from "node:stream";

async function* generator() { yield "g1"; await null; yield "g2"; }
const sources: [string, () => any][] = [
  ["array", () => ["a", "b"]],
  ["empty", () => []],
  ["set", () => new Set(["s1", "s2"])],
  ["string", () => "text"],
  ["buffer", () => Buffer.from("bytes")],
  ["generator", generator],
  ["promise", () => Promise.resolve("p")],
  ["readable", () => Readable.from(["r1", "r2"])],
  ["pair", () => ({ readable: ["x"] })],
];
for (const [name, source] of sources) {
  const chunks: string[] = [];
  for await (const chunk of Duplex.from(source())) chunks.push(String(chunk));
  console.log(name, chunks.join());
}

const settled = (name: string, stream: any) => new Promise<void>((resolve) => {
  const seen: string[] = [];
  for (const event of ["data", "end", "finish", "error"]) stream.on(event, (value: any) => seen.push(event + (value === undefined ? "" : ":" + (value.message ?? value))));
  stream.on("close", () => { console.log(name, seen.join(), stream.readableEnded, stream.writable, stream.destroyed); resolve(); });
});
await settled("events", Duplex.from(["a", "b"]));

// A source that is still written to after the call.
const live = new PassThrough();
live.write("early");
setTimeout(() => live.end("late"), 5);
await settled("live", Duplex.from({ readable: live } as any));

const written: string[] = [];
const sink = () => new Writable({ write(chunk, _encoding, callback) { written.push(String(chunk)); callback(); } });
const onlyWritable = Duplex.from({ writable: sink() } as any);
const first = settled("writable", onlyWritable);
onlyWritable.end("w");
await first;
// Each pair finishes, not only the first one of the program.
for (const name of ["both", "both again", "both once more"]) {
  const both = Duplex.from({ readable: ["x", "y"], writable: sink() } as any);
  let events = 0;
  const done = new Promise<void>((resolve) => { for (const event of ["end", "finish", "close"]) both.on(event, () => { if (++events === 3) resolve(); }); });
  both.resume();
  both.end("z");
  await done;
  console.log(name, both.readableEnded, both.writableFinished, written.join());
}

async function* failing() { yield "f"; throw new Error("source failed"); }
await settled("failing", Duplex.from(failing()));

// A stream source that fails before the first read.
for (const [name, source] of [["early", new Readable({ read() {} })], ["early array", Readable.from(["a"])]] as [string, Readable][]) {
  const wrapped = Duplex.from({ readable: source } as any);
  source.destroy(new Error("failed early"));
  await settled(name, wrapped);
}
