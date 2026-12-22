class Output extends ReadableStream<number> {}
class Sink extends WritableStream<number> {}

async function check(through: boolean, subclass: boolean, started: boolean) {
  console.log("through", through, "subclass", subclass, "started", started);
  const data = { start(c: ReadableStreamDefaultController<number>) {
    c.enqueue(42);
    c.enqueue(43);
    c.close();
  } };
  const out = subclass ? new Output(data) : new ReadableStream(data);
  const callbacks = {
    write(n: number) {
      console.log("write", n);
      Promise.resolve().then(() => console.log("write job"));
    },
    close() {
      console.log("close");
      Promise.resolve().then(() => console.log("close job"));
    },
  };
  const sink = subclass ? new Sink(callbacks) : new WritableStream(callbacks);
  const source = new ReadableStream({ start(c) { c.enqueue(11); c.close(); } });
  if (started) await Promise.resolve();
  Promise.resolve().then(() => console.log("before job"));
  let readable = out;
  if (through) {
    readable = source.pipeThrough({ readable: out, writable: sink });
  } else {
    source.pipeTo(sink).then(() => console.log("pipe done"));
  }
  console.log("returned", readable === out, sink.locked);
  const reader = readable.getReader();
  console.log("read", (await reader.read()).value);
  console.log("read", (await reader.read()).value);
  console.log("end", (await reader.read()).done);
  for (let i = 1; i <= 3; i++) {
    await Promise.resolve();
    console.log("job", i, sink.locked);
  }
}
async function run() {
  await check(true, false, false);
  await check(true, true, false);
  await check(false, false, false);
  await check(false, true, false);
  await check(true, true, true);
  await check(false, false, true);
}
run();
