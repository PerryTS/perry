class Src extends ReadableStream<number> {
  constructor(...args: any[]) { super(...args); }
}
async function run() {
  const src = new Src({ start(c) { c.enqueue(c.desiredSize); c.close(); } }, { highWaterMark: 5 });
  console.log("spread", (await src.getReader().read()).value);
}
run();
