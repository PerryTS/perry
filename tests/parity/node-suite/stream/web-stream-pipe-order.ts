// pipeTo submits a buffered chunk synchronously. Sink startup controls
// when the queued write may run.
async function check(delayed: boolean, warm: boolean) {
  const source = new ReadableStream<number>({
    start(c) { c.enqueue(1); c.close(); },
  });
  const sink = new WritableStream<number>({
    start() {
      console.log("start", delayed, warm);
      if (delayed) return Promise.resolve().then(() => console.log("started"));
    },
    write(n) { console.log("write", n); },
  }, {
    size(n) { console.log("size", n); return 1; },
  });
  if (warm) {
    await Promise.resolve();
    await Promise.resolve();
  }
  console.log("before");
  Promise.resolve().then(() => console.log("job"));
  const pending = source.pipeTo(sink);
  console.log("submitted");
  await pending;
  console.log("after", sink.locked);
}
async function run() {
  await check(false, false);
  await check(true, false);
  await check(false, true);
  await check(true, true);
}
run();
