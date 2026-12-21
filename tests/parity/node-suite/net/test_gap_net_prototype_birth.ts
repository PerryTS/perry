import { Server, Socket } from "node:net";
import { EventEmitter } from "node:events";
import { Duplex } from "node:stream";

const p = Server.prototype;
const { listen, close, address } = p;
const connect = Socket.prototype.connect;
console.log(Object.getOwnPropertyNames(p).join(","));
console.log(Object.keys(p).join(","));
console.log(Object.getPrototypeOf(p) === EventEmitter.prototype, typeof listen);
console.log(Object.getPrototypeOf(Socket.prototype) === Duplex.prototype, typeof connect);

const server = new Server();
const socket = new Socket();
console.log(server.listen === listen, server.close === close, server.address === address);
console.log(socket.connect === connect, address.call(server), server.listening);
p.address = () => null;
console.log(new Server().address === p.address, server.address !== address);
p.address = address;

const worker = new EventEmitter();
server._setupWorker(worker);
console.log(server._usingWorkers, server._workers[0] === worker);
worker.emit("exit", worker);
console.log(server._workers.length);
server.on("close", () => console.log("drained"));
server._emitCloseIfDrained();
console.log("queued");
