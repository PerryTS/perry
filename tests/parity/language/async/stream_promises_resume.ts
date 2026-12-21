import Stream, { promises, Readable, Writable } from "node:stream";
import streamPromises from "node:stream/promises";

async function run() {
  console.log(Stream.promises === promises, promises === streamPromises);
  const chunks: string[] = [];
  const sink = new Writable({
    write(chunk, _encoding, done) {
      chunks.push(chunk.toString());
      done();
    },
  });
  const result = await Stream.promises.pipeline(Readable.from(["x", "y"]), sink);
  console.log(chunks.join(""), result);
}
run();
