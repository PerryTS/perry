class Body extends ReadableStream<Uint8Array> {}
async function run() {
  const src = new Body({ start(c) { c.enqueue(new Uint8Array([65, 66])); c.close(); } });
  const response = new Response(src);
  console.log("body", response.body === src, await response.text());
}
run();
