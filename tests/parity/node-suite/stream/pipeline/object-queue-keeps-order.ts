// Queues that never empty: every object arrives once and in order, through
// user classes, with writers that finish at once, later, or in turns.
import { Readable, Transform, Writable, pipeline } from "node:stream";

const COUNT = 3000;

class Source extends Readable {
  next = 0;
  _read() {
    this.push(this.next === COUNT ? null : { id: this.next++ });
  }
}
class Twice extends Transform {
  _transform(chunk: any, _: string, done: () => void) {
    this.push({ id: chunk.id * 2 });
    this.push({ id: chunk.id * 2 + 1 });
    done();
  }
  _flush(done: () => void) {
    this.push({ id: COUNT * 2 });
    done();
  }
}
class Sink extends Writable {
  seen = 0;
  faults = 0;
  drains = 0;
  turn: number;
  constructor(turn: number, highWaterMark: number) {
    super({ objectMode: true, highWaterMark });
    this.turn = turn;
    this.on("drain", () => this.drains++);
    this.setMaxListeners(0);
  }
  _write(chunk: any, _: string, done: () => void) {
    if (chunk.id !== this.seen++) this.faults++;
    if (this.turn && this.seen % this.turn === 0) setImmediate(done);
    else done();
  }
  _final(done: () => void) {
    console.log("final", this.seen);
    done();
  }
}

for (const [turn, highWaterMark] of [[0, 16], [1, 16], [7, 16], [7, 1], [50, 200]]) {
  const sink = new Sink(turn, highWaterMark);
  await new Promise<void>((settled) => {
    pipeline(new Source({ objectMode: true }), new Twice({ objectMode: true }), sink, (error) => {
      console.log(turn, highWaterMark, error ?? "ok", sink.seen, sink.faults, sink.drains);
      settled();
    });
  });
}

// Two destinations of unequal speed: each gets every chunk.
{
  const source = new Source({ objectMode: true });
  const slow = new Sink(5, 4);
  const quick = new Sink(0, 4);
  source.pipe(slow);
  source.pipe(quick);
  await Promise.all([slow, quick].map((sink) => new Promise((done) => sink.on("finish", done))));
  console.log(slow.seen, slow.faults, quick.seen, quick.faults);
}
