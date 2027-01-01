import http2 from "node:http2";

// The listeners of a server are its own `_events`: the program reads the
// wrapper of a `once` listener, and hears of each removal.
const server: any = http2.createServer();
server.on("removeListener", (event: string, listener: any) => event !== "newListener" && console.log("removed", event, listener.name, typeof listener.listener));
function a() {} function b() {} function c() {}
server.once("request", a); server.on("request", b); server.once("request", c);
console.log(server.rawListeners("request").map((f: any) => `${f.name} ${typeof f.listener}`), server.listeners("request").map((f: any) => f.name));
server.removeListener("request", c); server.off("request", b); server.removeListener("request", a);
server.once("timeout", a); server.on("timeout", b); server.emit("timeout"); console.log(server.listenerCount("timeout"));
server.removeAllListeners("timeout");
