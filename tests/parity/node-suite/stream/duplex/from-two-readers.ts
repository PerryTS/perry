import { Duplex, PassThrough, Readable, Writable } from "node:stream";

// Two readers of one Duplex.from stream each get every chunk.
async function* slow() { for (const chunk of ["a", "b", "c"]) { await null; yield chunk; } }
const sources: [string, () => any][] = [["generator", () => ["a", "b", "c"].values()], ["async", slow]];
const readers: Record<string, (stream: any, seen: string[]) => void> = {
  data: (stream, seen) => { stream.on("data", (chunk: string) => seen.push(chunk)); },
  "for await": async (stream, seen) => { for await (const chunk of stream) seen.push(chunk); },
  pipe: (stream, seen) => { stream.pipe(new Writable({ objectMode: true, write(chunk, _encoding, callback) { seen.push(chunk); callback(); } })); },
};
for (const [name, source] of sources) {
  for (const first of Object.keys(readers)) {
    for (const second of Object.keys(readers)) {
      if (first === second) continue;
      const stream = Duplex.from(source());
      const closed = new Promise((resolve) => stream.on("close", resolve));
      const seen: string[][] = [[], []];
      readers[first](stream, seen[0]);
      readers[second](stream, seen[1]);
      await closed;
      await new Promise(setImmediate);
      console.log(name, first, "+", second + ":", seen[0].join(), "|", seen[1].join());
    }
  }
}

// pipe() from a stream that has ended still ends the destination.
const ended: [string, () => any][] = [
  ["Readable.from", () => Readable.from(["a"])],
  ["Duplex.from", () => Duplex.from(["a"])],
  ["PassThrough", () => { const stream = new PassThrough(); stream.end("a"); return stream; }],
];
for (const [name, make] of ended) {
  for (const end of [true, false]) {
    const stream = make().resume();
    await new Promise((resolve) => stream.on("data", () => {}).on("close", resolve));
    const sink = new Writable({ write(_chunk, _encoding, callback) { callback(); } });
    stream.pipe(sink, { end });
    await new Promise((resolve) => setTimeout(resolve, 5));
    console.log(name, "ended, pipe with end", end + ":", sink.writableFinished);
  }
}
