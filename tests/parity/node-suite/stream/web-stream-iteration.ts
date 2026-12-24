class Source extends ReadableStream<number> {}
async function run() {
  const src = new Source({ start(c) { c.enqueue(11); c.enqueue(12); c.close(); } });
  for await (const chunk of src) console.log("chunk", chunk);
  console.log("locked", src.locked);
}
run();
