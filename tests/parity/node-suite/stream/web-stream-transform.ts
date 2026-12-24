class Twice extends TransformStream<number, number> {}
async function run() {
  const t = new Twice({ transform(n, c) { c.enqueue(n * 2); } });
  const s = new ReadableStream({ start(c) { c.enqueue(7); c.close(); } });
  const out = s.pipeThrough(t);
  console.log("transform", out === t.readable, (await out.getReader().read()).value);
}
run();
