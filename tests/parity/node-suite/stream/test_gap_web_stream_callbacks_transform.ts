// The stream is the only caller. The callback bodies read a known field
// as well as their controller, chunk or reason parameters.
class Token { proof = 42; }
class Child extends TransformStream {
  constructor(config: any) { super(config); }
}
function transformer() {
  const token = new Token();
  return {
    start(startController: any) { console.log("start", token.proof, startController.desiredSize); },
    transform(chunk: any, controller: any) {
      console.log("transform", token.proof, chunk.value, typeof controller.enqueue);
      controller.enqueue(chunk.value);
    },
    flush(flushController: any) { console.log("flush", token.proof, typeof flushController.enqueue); },
  };
}
async function run() {
  const pair = new Child(transformer());
  const writer = pair.writable.getWriter();
  const reader = pair.readable.getReader();
  const read = reader.read();
  await writer.write({ value: 8 });
  console.log((await read).value);
  await writer.close();
}
run();
