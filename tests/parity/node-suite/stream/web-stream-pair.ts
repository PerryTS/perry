// A readable supplied by a transform pair must survive validation by identity.
class Output extends ReadableStream<number> {}
const readable = new Output({ start(c) { c.enqueue(42); c.close(); } });
const source = new ReadableStream({ start(c) { c.close(); } });
async function run() {
  const out = source.pipeThrough({ readable, writable: new WritableStream() });
  console.log(out === readable, (await out.getReader().read()).value);
}
run();
