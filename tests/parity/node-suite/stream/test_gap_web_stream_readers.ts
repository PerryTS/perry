class Source extends ReadableStream<number> {}
function make() {
  return new Source({ start(c) { c.enqueue(17); c.close(); } });
}
async function run() {
  const s = make();
  const r = s.getReader();
  console.log("reader", s.locked, (await r.read()).value, (await r.read()).done);
  r.releaseLock();
  console.log("released", s.locked);
  const [a, b] = make().tee();
  console.log("tee", (await a.getReader().read()).value, (await b.getReader().read()).value);
}
run();
