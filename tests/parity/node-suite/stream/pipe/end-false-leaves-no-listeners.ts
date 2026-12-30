import { Readable, Writable } from "node:stream";

// A source that ends takes its listeners off a destination that stays open.
const sink = new Writable({
  highWaterMark: 1,
  write(_chunk, _encoding, done) {
    setImmediate(done);
  },
});
let unpiped = 0;
sink.on("unpipe", () => unpiped++);
for (let round = 0; round < 3; round++) {
  const source = Readable.from([Buffer.from("ab"), Buffer.from("cd")], { objectMode: false });
  source.pipe(sink, { end: false });
  await new Promise<void>((done) => source.on("close", () => done()));
  await new Promise<void>((done) => setImmediate(done));
  const counts = ["drain", "unpipe", "error", "close", "finish"].map((e) => sink.listenerCount(e));
  console.log(round, unpiped, counts.join());
}
sink.end(() => console.log("finished"));
