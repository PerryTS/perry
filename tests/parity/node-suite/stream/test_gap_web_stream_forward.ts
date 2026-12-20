class Explicit extends ReadableStream<number> {
  constructor(source: UnderlyingSource<number>) { super(source); }
}
class Implicit extends ReadableStream<number> {
  initialLock = this.locked;
}
let starts = 0;
const opts = { start(c) { c.enqueue(++starts); c.close(); } };
async function run() {
  const a = new Explicit(opts);
  const b = new Implicit(opts);
  console.log("starts", starts, b.initialLock);
  console.log((await a.getReader().read()).value, (await b.getReader().read()).value);
}
run();
