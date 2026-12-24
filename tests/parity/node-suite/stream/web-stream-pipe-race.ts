// A competing tee reader must see the same interleaving as Node, including
// when the sink already has capacity for more than one write.
async function race(count: number, mark: number, slow: boolean, through: boolean) {
  let tick = 0;
  let clock = Promise.resolve();
  for (let i = 0; i < 48; i++) clock = clock.then(() => { tick++; });
  const events: string[] = [];
  let controller: ReadableStreamDefaultController<number>;
  const source = new ReadableStream<number>({
    start(c) {
      controller = c;
      if (count > 0) {
        for (let i = 1; i <= count; i++) c.enqueue(i);
        c.close();
      }
    },
  });
  const [a, b] = source.tee();
  const sink = new WritableStream<number>({
    write(n) {
      events.push("w" + n + "@" + tick);
      if (slow) return Promise.resolve().then(() => { events.push("a" + n + "@" + tick); });
    },
  }, { highWaterMark: mark });
  const input = through ? a.pipeThrough(new TransformStream<number, number>()) : a;
  const pipe = input.pipeTo(sink);
  const reader = b.getReader();
  if (count === 0) queueMicrotask(() => {
    for (let i = 1; i <= 3; i++) controller.enqueue(i);
    controller.close();
  });
  for (;;) {
    const item = await reader.read();
    if (item.done) break;
    events.push("r" + item.value + "@" + tick);
  }
  await pipe;
  await clock;
  console.log(count, mark, slow, through, events.join(" "));
}
async function run() {
  for (const n of [0, 1, 3, 8]) {
    await race(n, 1, false, false);
    await race(n, 1, true, false);
    await race(n, 4, false, false);
    await race(n, 4, true, false);
    await race(n, 1, false, true);
  }
}
run();
