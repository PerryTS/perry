// The stream is the only caller. The callback bodies read a known field
// as well as their controller, chunk or reason parameters.
class Token { proof = 42; }
class Child extends WritableStream {
  constructor(...args: any[]) { super(...args); }
}
function sink() {
  const token = new Token();
  return {
    start(startController: any) { console.log("start", token.proof, typeof startController.error); },
    write(chunk: any, writeController: any) {
      console.log("write", token.proof, chunk.value, typeof writeController.error);
    },
    close() { console.log("close", token.proof); },
    abort(abortReason: any) { console.log("abort", token.proof, abortReason.code); },
  };
}
async function run() {
  const writer = new Child(sink()).getWriter();
  await writer.write({ value: 8 });
  await writer.close();
  await new Child(sink()).getWriter().abort({ code: 9 });
}
run();
