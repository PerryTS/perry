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
