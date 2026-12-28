// The result of an operator reaches compose() and pipeline() with every chunk.
import { PassThrough, pipeline, Readable, Transform, Writable } from "node:stream";

const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
const read = (stream: any) =>
  new Promise((resolve) => {
    let text = "";
    stream.on("data", (chunk: any) => { text += `${chunk},`; });
    stream.on("end", () => resolve(`${text}end`));
    stream.on("error", (error: Error) => resolve(error.message));
  });
const source = () => Readable.from(["a", "b", "c"]) as any;
const later = async function* () {
  for (const chunk of ["a", "b", "c"]) {
    await wait(1);
    yield chunk;
  }
};
const upper = () => new Transform({
  objectMode: true,
  transform(chunk, _encoding, callback) { callback(null, String(chunk).toUpperCase()); },
});
const slow = () => new Transform({
  objectMode: true,
  transform(chunk, _encoding, callback) { setTimeout(() => callback(null, chunk), 2); },
});
const last = () => {
  let all = "";
  return new Transform({
    objectMode: true,
    transform(chunk, _encoding, callback) { all += chunk; callback(); },
    flush(callback) { callback(null, all); },
  });
};

console.log("map", await read(source().map((x: string) => `${x}!`).compose(new PassThrough())));
console.log("filter", await read(source().filter(() => true).compose(new PassThrough())));
console.log("flatMap", await read(source().flatMap((x: string) => [x, x]).compose(upper())));
console.log("take", await read(source().take(2).compose(upper())));
console.log("drop", await read(source().drop(1).compose(upper())));
console.log("later", await read((Readable.from(later()) as any).map((x: string) => x).compose(upper())));
console.log("slow stage", await read(source().map((x: string) => x).compose(slow())));
console.log("last chunk", await read(source().map((x: string) => x).compose(last())));
console.log("two", await read(source().map((x: string) => x).compose(upper()).compose(slow())));
console.log("after", await source().compose(upper()).map((x: string) => `${x}!`).toArray());

// The source is read as far as the result is.
let made = 0;
const endless = (Readable.from((function* () { while (true) yield made++; })()) as any)
  .map((x: number) => x * 2)
  .compose(slow());
const seen: number[] = [];
for await (const chunk of endless) if (seen.push(chunk) === 3) break;
console.log("endless", seen, made < 40);

// A function stage that returns the result.
const got: string[] = [];
const sink = new Writable({
  objectMode: true,
  write(chunk, _encoding, callback) { got.push(chunk); callback(); },
});
const finished = new Promise((resolve) => sink.on("finish", resolve));
pipeline(source(), ((stream: any) => stream.map((x: string) => `${x}?`)) as any, sink, () => {});
await finished;
console.log("pipeline", got);
