// #10925 -- a `SharedArrayBuffer` must not have its kind decided by the bytes that happen to sit in
// front of it.
import { spawn } from "perry/thread";
const top = new SharedArrayBuffer(16);
const topView = new Int32Array(top);
topView[0] = 7;
async function main() {
  const local = new SharedArrayBuffer(16);
  const a = new Int32Array(local);
  const b = new Uint8Array(local);
  a[0] = 0x01020304;
  console.log("views", b[0], b[3]);
  const fromCapture = await spawn(() => {
    const v = new Int32Array(local);
    Atomics.add(v, 1, 5);
    return Atomics.load(v, 0);
  });
  console.log("capture", fromCapture, Atomics.load(a, 1));
  const fromTop = await spawn(() => {
    const v = new Int32Array(top);
    Atomics.store(v, 1, 99);
    return Atomics.load(v, 0);
  });
  console.log("module-level", fromTop, Atomics.load(topView, 1));
}
main();
