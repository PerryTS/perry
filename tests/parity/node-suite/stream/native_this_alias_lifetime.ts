// A native-this alias (`http.ServerResponse.call(this, req)`, #10454; the light-my-request
// `Response` that fastify's `inject` builds per request) must not keep its object alive. The alias
// used to sit in a thread-local table that rooted every aliased object forever: a churn of ...
// parity-node-argv: --expose-gc
import * as http from "node:http";
import * as util from "node:util";
import { Writable } from "node:stream";
declare function gc(): void;
const H: any = http;
function Response(this: any, req: any) {
  H.ServerResponse.call(this, req);
  this.payload = new Array(256).fill(0);
  this.once('close', () => { this.payload[0] = 1; });
  this.once('error', () => { this.payload[0] = 2; });
  const socket = new Writable({ write(chunk: any, encoding: any, cb: any) { cb(); } });
  socket.on('error', () => { this.payload[0] = 3; });
  this.assignSocket(socket);
}
util.inherits(Response as any, H.ServerResponse);
const weak: WeakRef<any>[] = [];
let kept: any = null;
for (let i = 0; i < 20000; i++) {
  const r = new (Response as any)({ method: "GET" });
  r.setHeader("x-i", String(i));
  if (i % 200 === 0) weak.push(new WeakRef(r));
  if (i === 1234) kept = r;
}
setTimeout(() => {
  gc();
  setTimeout(() => {
    gc();
    const live = weak.filter((w) => w.deref() !== undefined).length;
    console.log("tracked " + weak.length);
    console.log("live " + live);
    console.log("kept " + kept.getHeader("x-i") + " " + (kept.setHeader("y", "1") === kept));
  }, 0);
}, 0);
