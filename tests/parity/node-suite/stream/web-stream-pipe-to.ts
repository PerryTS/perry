class Source extends ReadableStream<number> {}
class Sink extends WritableStream<number> {}
async function run() {
  const s = new Source({ start(c) { c.enqueue(23); c.close(); } });
  await s.pipeTo(new WritableStream({ write(n) { console.log("source", n); } }));
  const sink = new Sink({
    start() { console.log("start"); },
    write(n) { console.log("sink", n); },
    close() { console.log("close"); },
  });
  const direct = new ReadableStream({ start(c) { c.enqueue(24); c.close(); } });
  await direct.pipeTo(sink);
  console.log("locked", s.locked, sink.locked);
}
run();
