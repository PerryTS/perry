// Force allocations on both sides of the backpressure transition.
function allocate(value: number) {
  const rows = [];
  for (let i = 0; i < 1024; i++) rows.push({ n: value, label: "chunk-" + i });
  return rows[1023].n;
}
async function run() {
  const source = new ReadableStream({
    start(c) {
      for (let i = 0; i < 64; i++) c.enqueue({ n: i });
      c.close();
    },
  });
  const [a, b] = source.tee();
  const reader = b.getReader();
  const writes: number[] = [];
  const sizes: number[] = [];
  const sink = new WritableStream({
    write(value) { writes.push(allocate(value.n)); },
  }, {
    highWaterMark: 1,
    size(value) { sizes.push(allocate(value.n)); return 1; },
  });
  const pipe = a.pipeTo(sink);
  let total = 0;
  for (;;) {
    const item = await reader.read();
    if (item.done) break;
    total += item.value.n;
  }
  await pipe;
  console.log("tee", total, sink.locked);
  console.log("size", sizes.join(","));
  console.log("write", writes.join(","));
}
run();
