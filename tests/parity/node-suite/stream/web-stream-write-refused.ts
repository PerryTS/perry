// A write the stream refuses returns a promise that rejects: a closed stream
// with a TypeError, an errored stream with its error, a stream erroring while
// a write is in flight with the controller's error. Each refusal allocates
// around the returned request, so the loop keeps the heap busy.
async function refused(label: string, write: () => Promise<void>) {
  const garbage: number[][] = [];
  for (let i = 0; i < 200; i++) garbage.push(new Array(64).fill(i));
  const pending = write();
  for (let i = 0; i < 200; i++) garbage.push(new Array(64).fill(i));
  try {
    await pending;
    console.log(label, "fulfilled");
  } catch (e) {
    const err = e as { name?: string; message?: string; tag?: string };
    console.log(label, "rejected", err instanceof TypeError, err.name, err.tag ?? "-");
  }
  console.log(label, "kept", garbage.length);
}

async function run() {
  const closed = new WritableStream<number>({ write(n) { console.log("sink", n); } });
  const closedWriter = closed.getWriter();
  await closedWriter.close();
  for (let i = 0; i < 3; i++) await refused("closed " + i, () => closedWriter.write(i));

  let ctl!: WritableStreamDefaultController;
  const errored = new WritableStream<number>({ start(c) { ctl = c; } });
  const erroredWriter = errored.getWriter();
  erroredWriter.closed.catch(() => {});
  ctl.error({ tag: "boom" });
  for (let i = 0; i < 3; i++) await refused("errored " + i, () => erroredWriter.write(i));

  let finish!: () => void;
  let erroring!: WritableStreamDefaultController;
  const slow = new WritableStream<number>({
    start(c) { erroring = c; },
    write() { return new Promise<void>((resolve) => { finish = resolve; }); },
  });
  const slowWriter = slow.getWriter();
  slowWriter.closed.catch(() => {});
  const first = slowWriter.write(0);
  await Promise.resolve();
  await Promise.resolve();
  erroring.error({ tag: "late" });
  await refused("erroring", () => slowWriter.write(1));
  finish();
  await first.then(() => console.log("first fulfilled"), () => console.log("first rejected"));
  await refused("after", () => slowWriter.write(2));
}
run();
