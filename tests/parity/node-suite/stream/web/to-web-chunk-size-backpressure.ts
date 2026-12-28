import { Writable } from "node:stream";

// A chunk at or over the stream's high water mark raises backpressure on the
// web side: `writer.ready` waits until it is written. A string counts its length.
const chunks: [string, any][] = [
  ["Buffer", Buffer.alloc(64, 97)],
  ["string", "a".repeat(64)],
  ["mark", "a".repeat(16)],
  ["below", "a".repeat(15)],
  ["short", "abc"],
  ["wide", "ñ".repeat(9)],
  ["joined", ["a".repeat(8), "b".repeat(9)].join("") + "c"],
];
for (const [name, chunk] of chunks) {
  let finishWrite: any;
  const stream = new Writable({
    highWaterMark: 16,
    write(_chunk, _encoding, done) { finishWrite = done; },
  });
  const writer = Writable.toWeb(stream).getWriter();
  await writer.ready;
  const written = writer.write(chunk);
  let ready = false;
  writer.ready.then(() => { ready = true; });
  const desired = writer.desiredSize;
  await new Promise((done) => setTimeout(done, 10));
  console.log(name, desired, "backpressure:", !ready);
  finishWrite();
  await written;
  await writer.close();
}
