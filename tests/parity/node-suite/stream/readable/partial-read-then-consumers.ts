// What `read(n)` leaves in the buffer is what every other consumer of the
// stream sees: operators, iteration, pipeline, compose and an exchanged state.
import { PassThrough, Readable, pipeline } from "node:stream";

const text = (value: unknown) => String(value);
const readable = () => new Readable({ read() {} }) as any;

function partlyRead() {
  const source = readable();
  for (const chunk of ["aa", "bbb", "cc"]) source.push(chunk);
  source.push(null);
  source.read(3);
  return source;
}

async function main() {
  console.log("length", partlyRead().readableLength);
  console.log("map", (await partlyRead().map(text).toArray()).join());
  console.log("take", (await partlyRead().take(1).toArray()).map(text).join());
  console.log("drop", (await partlyRead().drop(1).toArray()).map(text).join());

  const iterated: string[] = [];
  for await (const chunk of partlyRead()) iterated.push(text(chunk));
  console.log("iterate", iterated.join());

  const through = new PassThrough();
  const piped: string[] = [];
  through.on("data", (chunk) => piped.push(text(chunk)));
  await new Promise<void>((done) => pipeline(partlyRead(), through, () => done()));
  console.log("pipeline", piped.join());

  const composed: string[] = [];
  const stage = async function* (source: AsyncIterable<unknown>) {
    for await (const chunk of source) composed.push(text(chunk));
  };
  for await (const _ of partlyRead().compose(stage)) {
    // The stage yields nothing.
  }
  console.log("compose", composed.join());

  const from = readable();
  const to = readable();
  for (const chunk of ["one", "two", "three"]) from.push(chunk);
  from.read(2);
  to.push("own");
  const own = to._readableState;
  to._readableState = from._readableState;
  console.log("given", to.readableLength, text(to.read(2)), to.readableLength, from.readableLength);
  from._readableState = own;
  console.log("swapped", text(from.read()), text(to.read(1)), text(to.read()), to.readableLength);
}

main();
