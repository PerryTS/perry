// Regression test for same-thread `MessageChannel`/`MessagePort` message delivery. Previously
// `MessagePort.postMessage` was a no-op and `onmessage` was a plain null field, so messages were
// silently dropped — a program using a `port1.onmessage = cb; port2.postMessage(0)` ...
const mc = new MessageChannel();
setTimeout(() => { console.log("TIMEOUT"); process.exit(2); }, 3000);
mc.port1.onmessage = (e: any) => {
  console.log("got", e.data, e.type);
  process.exit(0);
};
mc.port2.postMessage("ping");
