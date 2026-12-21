// The stream is the only caller. The callback bodies read a known field
// as well as their controller, chunk or reason parameters.
class Token { proof = 42; }
class Child extends ReadableStream {}
function source() {
  const token = new Token();
  return {
    start(startController: any) { console.log("start", token.proof, startController.desiredSize); },
    pull(pullController: any) {
      console.log("pull", token.proof, pullController.desiredSize);
      pullController.enqueue(8);
    },
    cancel(cancelReason: any) { console.log("cancel", token.proof, cancelReason.code); },
  };
}
async function run() {
  const reader = new Child(source()).getReader();
  console.log((await reader.read()).value);
  await reader.cancel({ code: 9 });
}
run();
