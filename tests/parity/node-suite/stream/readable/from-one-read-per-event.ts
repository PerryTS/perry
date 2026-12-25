// A 'readable' listener that takes one chunk per event gets every chunk and
// the end, whatever the source is; so does what reads on after a first read().
import { Duplex, Readable } from "node:stream";

const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
async function* slow() { for (const chunk of ["s1", "s2", "s3"]) { await wait(1); yield chunk; } }
async function* quick() { yield "q1"; await null; yield "q2"; yield "q3"; }
function* failing() { yield "f1"; yield "f2"; throw new Error("source failed"); }
const sources: [string, () => any][] = [
  ["array", () => ["a", "b", "c"]],
  ["one", () => ["only"]],
  ["set", () => new Set(["x", "y"])],
  ["generator", () => ["g1", "g2", "g3"].values()],
  ["slow", slow],
  ["quick", quick],
  ["failing", failing],
];
const listeners: [string, (stream: any, seen: string[]) => void][] = [
  ["one read", (stream, seen) => stream.on("readable", () => { const chunk = stream.read(); if (chunk !== null) seen.push(chunk); })],
  ["read later", (stream, seen) => stream.on("readable", () => setTimeout(() => { const chunk = stream.read(); if (chunk !== null) seen.push(chunk); }, 1))],
  ["sized read", (stream, seen) => stream.on("readable", () => { const chunk = stream.read(1); if (chunk !== null) seen.push(chunk); })],
  ["read all", (stream, seen) => stream.on("readable", () => { let chunk; while ((chunk = stream.read()) !== null) seen.push(chunk); })],
  ["first read, then data", (stream, seen) => stream.once("readable", () => { seen.push(stream.read()); stream.on("data", (chunk: any) => seen.push(chunk)); stream.resume(); })],
];
const wraps: [string, (source: any) => any][] = [["Readable", (source) => Readable.from(source)], ["Duplex", (source) => Duplex.from(source)]];
for (const [wrap, from] of wraps) {
  for (const [name, source] of sources) {
    for (const [how, listen] of listeners) {
      const stream = from(source());
      const seen: string[] = [];
      stream.on("error", (error: Error) => seen.push(error.message));
      stream.on("end", () => seen.push("end"));
      const closed = new Promise((resolve) => stream.on("close", () => resolve("closed")));
      listen(stream, seen);
      console.log(wrap, name, how + ":", await Promise.race([closed, wait(500)]), seen.join());
    }
    // The listener is gone when the loop starts: it gets all the chunks that are left.
    const peeked = from(source());
    const seen: string[] = [];
    await new Promise<void>((resolve) => {
      const first = () => { seen.push(peeked.read()); peeked.removeListener("readable", first); resolve(); };
      peeked.on("readable", first);
    });
    try { for await (const chunk of peeked) seen.push(chunk); } catch (error: any) { seen.push(error.message); }
    console.log(wrap, name, "first read, then for await:", seen.join());
  }
}

// No read, no more events.
for (const [wrap, from] of wraps) {
  const stream = from(["a", "b"]);
  let events = 0;
  stream.on("readable", () => events++);
  await wait(10);
  console.log(wrap, "reads nothing:", events, stream.readableEnded);
}

// In object mode any size takes one whole chunk, whoever made the stream.
const pushed = new Readable({ objectMode: true, read() {} });
for (const chunk of ["first", { second: 2 }, ["third"], null]) pushed.push(chunk);
console.log("pushed:", pushed.read(2), pushed.read(50), pushed.read(1), pushed.read(3));
