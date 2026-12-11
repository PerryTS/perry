// Regression test for same-thread `MessageChannel`/`MessagePort` message delivery. Previously
// `MessagePort.postMessage` was a no-op and `onmessage` was a plain null field, so messages were
// silently dropped — a program using a `port1.onmessage = cb; port2.postMessage(0)` ...
const mc = new MessageChannel();
setTimeout(() => { console.log("TIMEOUT"); process.exit(2); }, 3000);
const got: number[] = [];
let count = 0;
mc.port1.onmessage = (e: any) => {
  got.push(e.data);
  count++;
  if (count < 4) {
    mc.port2.postMessage(count + 1);
  } else {
    console.log(got.join(","));
    process.exit(0);
  }
};
mc.port2.postMessage(1);
