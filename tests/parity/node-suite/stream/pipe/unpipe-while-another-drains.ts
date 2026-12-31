import { Readable, Writable } from "node:stream";

// A source with two destinations waits until every full one has drained, and an
// unpiped destination no longer holds it up.
type When = "in its 'drain'" | "while it is full" | "in its write" | "never";

function run(when: When, listenBeforePipe: boolean): Promise<void> {
  return new Promise((done) => {
    const total = 300;
    let made = 0;
    const source = new Readable({
      objectMode: true,
      highWaterMark: 4,
      read() {
        this.push(made < total ? { id: made++ } : null);
      },
    });
    const counts = { kept: 0, left: 0 };
    let unpiped = false;
    const leave = () => {
      unpiped = true;
      source.unpipe(left);
    };
    const kept = new Writable({
      objectMode: true,
      highWaterMark: 4,
      write(_chunk, _encoding, done) {
        if (++counts.kept % 5) done();
        else setImmediate(done);
      },
    });
    const left = new Writable({
      objectMode: true,
      highWaterMark: 4,
      write(_chunk, _encoding, done) {
        counts.left++;
        if (when === "while it is full" && counts.left === 50) setImmediate(leave);
        else if (when === "in its write" && counts.left === 50) leave();
        else if (counts.left % 3) done();
        else setImmediate(done);
      },
    });
    const onDrain = () => {
      if (when === "in its 'drain'" && counts.left > 100 && !unpiped) leave();
    };
    if (listenBeforePipe) left.on("drain", onDrain);
    source.pipe(kept);
    source.pipe(left);
    if (!listenBeforePipe) left.on("drain", onDrain);

    // A source that never resumes leaves nothing to wait for: the program ends early.
    kept.on("finish", () => {
      console.log(when, listenBeforePipe, counts.kept, when === "never" ? "" : counts.left);
      if (when !== "never") return done();
      if (left.writableFinished) return done();
      left.on("finish", () => done());
    });
  });
}

const cases: When[] = ["in its 'drain'", "while it is full", "in its write", "never"];
for (const when of cases) {
  for (const before of [true, false]) await run(when, before);
}

// The last destination leaves while the source waits for it: a 'data' listener
// goes on, and without one the source stays paused.
for (const listens of [true, false]) {
  let made = 0;
  let seen = 0;
  const source = new Readable({
    objectMode: true,
    read() {
      this.push(made < 40 ? made++ : null);
    },
  });
  const full = new Writable({ objectMode: true, highWaterMark: 2, write() {} });
  if (listens) source.on("data", () => seen++);
  source.pipe(full);
  await new Promise((r) => setImmediate(r));
  console.log("waits", source.isPaused(), full.listenerCount("drain"));
  source.unpipe(full);
  await new Promise((r) => setImmediate(r));
  console.log("left", source.isPaused(), full.listenerCount("drain"), seen);
}
