// resume() without a listener reads a stream of Readable.from() to its end.
import { Duplex, Readable } from "node:stream";

const read = async (name: string, stream: Readable) => {
  stream.on("error", (error) => console.log(name, "error", error.message));
  const closed = new Promise((resolve) => stream.on("close", resolve));
  stream.resume();
  await closed;
  console.log(name, stream.readableEnded, stream.readableLength);
};

await read("array", Readable.from(["a", "b"]));
await read("duplex", Duplex.from(["a", "b"]));
await read("generator", Readable.from((function* () {
  try {
    yield 1;
    yield 2;
  } finally {
    console.log("closed the generator");
  }
})()));
await read("async generator", Readable.from((async function* () {
  yield 1;
  await null;
  yield 2;
})()));
await read("fails", Readable.from((async function* () {
  yield 1;
  throw new Error("bad");
})()));

const paused = Readable.from(["a", "b"]);
paused.resume();
paused.pause();
await new Promise((resolve) => setTimeout(resolve, 5));
console.log("paused", paused.destroyed);
paused.resume();
await new Promise((resolve) => paused.on("close", resolve));
console.log("resumed", paused.destroyed);
