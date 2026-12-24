// Regression test for same-thread `MessageChannel`/`MessagePort` message delivery. Previously
// `MessagePort.postMessage` was a no-op and `onmessage` was a plain null field, so messages were
// silently dropped — a program using a `port1.onmessage = cb; port2.postMessage(0)` ...
const mc = new MessageChannel();
setTimeout(() => { console.log("TIMEOUT"); process.exit(2); }, 3000);
let viaListener = false;
let viaOnmessage = false;
const done = () => {
  if (viaListener && viaOnmessage) { console.log("both"); process.exit(0); }
};
mc.port1.addEventListener("message", (e: any) => { viaListener = true; done(); });
mc.port1.onmessage = (e: any) => { viaOnmessage = true; done(); };
mc.port2.postMessage("x");
