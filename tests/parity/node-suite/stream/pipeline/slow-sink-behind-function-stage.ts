// A sink that takes one chunk at a time gets all that a function stage gives.
import { pipeline, Readable, Writable } from "node:stream";

const got: string[] = [];
const sink = new Writable({
  highWaterMark: 1,
  write(chunk, _encoding, callback) { got.push(String(chunk)); setTimeout(callback, 5); },
});
pipeline(
  Readable.from(["1", "2", "3"]),
  async function* (source: any) { yield* source; },
  sink,
  (error: any) => console.log(got.join(), error ?? "ok"),
);
