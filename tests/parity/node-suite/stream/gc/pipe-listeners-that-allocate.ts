// parity-env: PERRY_GC_MOVING_LOOP_POLLS=1 PERRY_GC_SCHEDULE_SEED=12 PERRY_GC_SCHEDULE_RATE=1 PERRY_GC_SCHEDULE_ALLOC_KB=0 PERRY_GC_PROTECT_FROMSPACE=1
import { Readable, Writable } from "node:stream";

// The listeners of a pipe allocate, so the streams move while the pipe pauses,
// resumes, unpipes and writes on.
let held: object[] = [];
const work = () => {
  held = [];
  for (let i = 0; i < 30; i++) held.push({ i, text: "x" + i });
};

for (let round = 0; round < 4; round++) {
  let made = 0;
  let sum = 0;
  const source = new Readable({
    objectMode: true,
    highWaterMark: 3,
    read() {
      this.push(made < 24 ? { id: made++, pad: [round] } : null);
    },
  });
  source.on("pause", work);
  source.on("resume", work);
  const sink = () => {
    let count = 0;
    return new Writable({
      objectMode: true,
      highWaterMark: 2,
      write(chunk, _encoding, done) {
        work();
        sum += chunk.id + chunk.pad.length;
        if (++count % 4) setImmediate(done);
        else done();
      },
    });
  };
  const [first, second] = [sink(), sink()];
  second.on("unpipe", work);
  source.pipe(first);
  source.pipe(second);
  if (round % 2) {
    let drains = 0;
    second.on("drain", () => {
      if (++drains === 3) console.log(source.unpipe(second) === source);
    });
  }
  await new Promise<void>((done) => first.on("finish", () => done()));
  if (!(round % 2)) console.log(round, made, sum);
  console.log(round, made, source.pause() === source, held.length);
}
