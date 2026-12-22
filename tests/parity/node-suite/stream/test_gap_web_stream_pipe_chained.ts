class Sink extends WritableStream<number> {
  constructor() {
    super({
      write(n) { console.log("write", n); },
      close() { console.log("close"); },
    });
  }
}
async function run() {
  const sink = new Sink();
  const writer = sink.getWriter();
  console.log("writer", sink.locked);
  writer.releaseLock();
  await new ReadableStream({ start(c) { c.enqueue(8); c.close(); } }).pipeTo(sink);
  console.log("closed", sink.locked);
}
run();
