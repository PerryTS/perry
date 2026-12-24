import * as net from "node:net";
import * as https from "node:https";
import * as tls from "node:tls";
import { EventEmitter } from "node:events";
const Server = https.Server;
const s = new Server();
console.log("chain",
  Object.getPrototypeOf(s) === https.Server.prototype,
  Object.getPrototypeOf(https.Server.prototype) === tls.Server.prototype,
  Object.getPrototypeOf(tls.Server.prototype) === net.Server.prototype,
  Object.getPrototypeOf(net.Server.prototype) === EventEmitter.prototype);
const emit = s.emit;
s.emit = function(this: any, event: string, ...args: any[]) {
  console.log("emit", event, this === s, args.length);
  return emit.call(this, event, ...args);
};
s.on("tlsClientError", function(this: any, error: any, conn: any) {
  console.log("tlsClientError", this === s, !!error, !!conn);
  s.close(function(this: any) { console.log("closed", this === s); });
});
s.listen(0, "127.0.0.1", function(this: any) {
  console.log("listening", this === s);
  const c = net.connect((s.address() as any).port, "127.0.0.1", () => { c.end("GET / HTTP/1.1\r\n\r\n"); });
  c.on("error", () => {});
});
