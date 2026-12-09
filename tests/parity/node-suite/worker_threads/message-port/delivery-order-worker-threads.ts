import { MessageChannel } from "node:worker_threads";
const log: string[] = [];
const ch = new MessageChannel();
const p1 = ch.port1, p2 = ch.port2;
p1.onmessage = function (e: MessageEvent) {
  log.push("msg" + e.data);
  if (e.data === 1) {
    p2.postMessage(2);
    setImmediate(() => log.push("imm-in-handler"));
    Promise.resolve().then(() => log.push("micro-in-handler"));
  }
  if (e.data === 2) {
    setTimeout(() => { p2.postMessage(3); setImmediate(() => log.push("imm-after-timer-post")); }, 0);
  }
  if (e.data === 3) p1.close();
};
setTimeout(() => log.push("timeout0"), 0);
setImmediate(() => log.push("immediate"));
p2.postMessage(1);
const t = Date.now();
while (Date.now() - t < 20) {}
setTimeout(() => console.log(log.join(" ")), 60);
