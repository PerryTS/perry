import { Duplex, Readable } from "node:stream";

// A 'readable' listener reads by itself: resume() drops nothing.
const wraps: [string, (source: any) => any][] = [
  ["Readable", (source) => Readable.from(source)],
  ["Duplex", (source) => Duplex.from(source)],
];
const sources: [string, () => any][] = [
  ["array", () => ["a", "b"]],
  ["generator", () => ["a", "b"].values()],
];
for (const [wrap, from] of wraps) {
  for (const [name, source] of sources) {
    for (const reads of [false, true]) {
      const stream = from(source());
      const seen: string[] = [];
      stream.on("readable", () => { let chunk; while (reads && (chunk = stream.read()) !== null) seen.push(chunk); });
      stream.resume();
      await new Promise((resolve) => setTimeout(resolve, 10));
      console.log(wrap, name, reads, seen.join(), stream.read(), stream.destroyed);
    }
  }
}

// Nor does it take chunks from a reader that comes after it.
async function* slow() { for (const chunk of ["a", "b", "c"]) { await null; yield chunk; } }
const all: [string, () => any][] = [["array", () => ["a", "b", "c"]], ["generator", () => ["a", "b", "c"].values()], ["async", slow]];
const readers: [string, (stream: any, seen: string[]) => any][] = [
  ["listener", (stream, seen) => { stream.on("readable", () => { let chunk; while ((chunk = stream.read()) !== null) seen.push(chunk); }); }],
  ["for await", async (stream, seen) => { for await (const chunk of stream) seen.push(chunk); }],
  ["removed listener, data", (stream, seen) => {
    const none = () => {};
    stream.on("readable", none).resume();
    stream.removeListener("readable", none).on("data", (chunk: string) => seen.push(chunk));
  }],
];
for (const [wrap, from] of wraps) {
  for (const [name, source] of all) {
    for (const [reader, read] of readers) {
      const stream = from(source());
      const seen: string[] = [];
      const closed = new Promise((resolve) => stream.on("close", resolve));
      stream.resume();
      read(stream, seen);
      await Promise.race([closed, new Promise((resolve) => setTimeout(resolve, 1000))]);
      console.log(wrap, name, "resume, " + reader + ":", seen.join(), stream.readableEnded, stream.destroyed);
    }
  }
}
