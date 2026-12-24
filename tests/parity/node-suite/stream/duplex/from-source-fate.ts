// Duplex.from and its source share their fate: read by 'readable', iterated,
// failed before a read, or destroyed.
import { Duplex, Readable, Writable } from "node:stream";

const settle = () => new Promise((resolve) => setTimeout(resolve, 10));
const watch = (stream: any, seen: string[], prefix = "") => {
  for (const event of ["end", "finish", "error", "close"]) stream.on(event, (value: any) => seen.push(prefix + event + (value ? " " + value.message : "")));
  return stream;
};

function* generator() { yield "1"; yield "2"; yield "3"; }
async function* asyncGenerator() { yield "1"; await null; yield "2"; }
const sources: [string, () => any][] = [
  ["array", () => ["1", "2"]],
  ["generator", () => generator()],
  ["async generator", () => asyncGenerator()],
  ["stream", () => { const source = new Readable({ objectMode: true, read() {} }); for (const chunk of ["1", "2", null]) source.push(chunk); return source; }],
];
for (const [name, source] of sources) {
  const read: string[] = [];
  const byHand = watch(Duplex.from(source()), read);
  byHand.on("readable", () => { let chunk; while ((chunk = byHand.read()) !== null) read.push(chunk); });
  await settle();
  console.log(name, "readable:", read.join(), byHand.destroyed);

  const events: string[] = [];
  const iterated = watch(Duplex.from(source()), events);
  let chunks = "";
  for await (const chunk of iterated) chunks += chunk;
  await settle();
  console.log(name, "iterated:", chunks, events.join(), iterated.destroyed);
}

// Nobody reads the Duplex, and its source fails.
const unread: string[] = [];
const source = new Readable({ read() {} });
const wrapped = watch(Duplex.from({ readable: source } as any), unread);
source.destroy(new Error("source failed"));
await settle();
console.log("source failed:", unread.join(), wrapped.destroyed);

// The source fails, or the Duplex is destroyed, while a read waits for more.
for (const side of ["source", "duplex"]) {
  const open = new Readable({ read() {} });
  open.on("error", () => {});
  open.push("a");
  const waiting = Duplex.from({ readable: open } as any);
  setTimeout(() => (side === "source" ? open : waiting).destroy(new Error(side + " failed")), 5);
  let text = "";
  try { for await (const chunk of waiting) text += chunk; text += ", end"; } catch (error: any) { text += ", " + error.message; }
  await settle();
  console.log("waiting:", text, waiting.destroyed, open.destroyed);
}

// A destroyed Duplex does not leave its source open.
for (const error of [undefined, new Error("mine")]) {
  for (const read of [false, true]) {
    const seen: string[] = [];
    const open = watch(new Readable({ read() {} }), seen);
    open.push("a");
    const duplex: any = Duplex.from({ readable: open } as any);
    duplex.on("error", () => {});
    if (read) { duplex.once("data", () => duplex.destroy(error)); } else duplex.destroy(error);
    await settle();
    console.log("destroyed", read, String(error), seen.join(), open.destroyed);
  }
}

// A sink alone, and a Blob.
const written: string[] = [];
const toSink = watch(Duplex.from(new Writable({ write(chunk, _encoding, callback) { written.push(String(chunk)); callback(); } }) as any), written);
toSink.write("a");
toSink.end("b");
await settle();
console.log("writable:", written.join(), toSink.readable, toSink.destroyed);
for await (const chunk of Duplex.from(new Blob(["blob"]) as any)) console.log("blob:", Buffer.from(chunk).toString());
