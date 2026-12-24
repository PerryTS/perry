import net from "node:net";
import { createHistogram } from "node:perf_hooks";
// A constructor kept before its replacement.
const Socket: any = net.Socket;
(net as any).Socket = function () { return "fake"; };
console.log((net as any).Socket(), Socket() instanceof Socket, typeof Socket().write, Reflect.apply(Socket, undefined, []) instanceof Socket);
(net as any).Socket = Socket;
console.log(net.Socket === Socket);
// A method of an instance kept before its replacement runs the native method.
const h: any = createHistogram();
const record = h.record;
h.record = (n: number) => { record.call(h, n + 1); return "wrapped"; };
console.log(h.record(4), h.count, h.min);
