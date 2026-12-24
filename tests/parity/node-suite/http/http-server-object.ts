import * as http from "node:http";
import * as net from "node:net";
import { EventEmitter } from "node:events";

const server: any = http.createServer();
console.log(Reflect.ownKeys(server).map(String).join(","));
console.log(server instanceof http.Server, server instanceof net.Server, server instanceof EventEmitter);
console.log(server.emit === EventEmitter.prototype.emit, server.listen === net.Server.prototype.listen);
const proto = Object.getPrototypeOf(server);
console.log(Object.getPrototypeOf(proto) === net.Server.prototype);
for (const name of ["listen", "address", "ref", "unref", "close"]) {
    console.log(name, Object.hasOwn(proto, name), proto[name] === (net.Server.prototype as any)[name]);
}
console.log(Object.getPrototypeOf(server._events) === null, server.eventNames().map(String).join(","), server._eventsCount);
server.headersTimeout = 20000;
server.custom = { value: 7 };
console.log(server.headersTimeout, server.custom.value, Object.keys(server).slice(-1)[0]);
console.log(Object.getOwnPropertyDescriptor(server, "custom")?.enumerable);
