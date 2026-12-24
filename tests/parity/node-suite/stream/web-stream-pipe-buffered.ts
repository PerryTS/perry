// Each completed write clears backpressure in time to start the next one.
async function run() {
  const sink = new WritableStream({
    write(n: number) {
      console.log("write", n);
      return Promise.resolve().then(() => console.log("accepted", n));
    },
    close() { console.log("close"); },
  });
  const source = new ReadableStream({
    start(c) { c.enqueue(1); c.enqueue(2); c.close(); },
  });
  const out = new ReadableStream({
    start(c) { c.enqueue(10); c.enqueue(20); c.close(); },
  });
  const reader = source.pipeThrough({ readable: out, writable: sink }).getReader();
  console.log("return");
  console.log("read", (await reader.read()).value);
  console.log("read", (await reader.read()).value);
  console.log("end", (await reader.read()).done);
  for (let i = 0; i < 5; i++) {
    await Promise.resolve();
    console.log("job", i, sink.locked);
  }
}
run();
