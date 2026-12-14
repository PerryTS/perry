// #10821 / #340 / #341 — a timer handle must not be able to BE another family's handle.
import * as net from "node:net";
const anyv = (x: any) => x;
// The first registered native handle and the first timer are both id 1.
const srv: any = net.createServer(() => {});
const t: any = setTimeout(() => { console.log("4 TIMER FIRED"); }, 60);
console.log("1 typeof:", typeof srv, typeof t);
console.log("2 server === timer:", anyv(srv) === anyv(t));
const m = new Map(); m.set(srv, "server"); m.set(t, "timer");
console.log("3 map size:", m.size, m.get(srv), m.get(t));
// Type-erased on purpose: this is the call that used to be swallowed by the
// timer arm and clear the timer instead of closing the server.
anyv(srv).close();
setTimeout(() => { console.log("5 done"); }, 200);
