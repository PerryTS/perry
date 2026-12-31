// The listeners of an http2 server run in order, prepended and one-shot ones too.
import * as http2 from "node:http2";

const order: string[] = [];
const server: any = http2.createServer((_, res) => { order.push("handler"); res.end("x"); });
server.on("custom", () => order.push("b"));
server.once("custom", () => order.push("c"));
server.on("custom", () => order.push("d"));
server.prependListener("custom", (x: number) => order.push("a" + x));
server.prependOnceListener("custom", function (this: any) { order.push("o" + (this === server)); });
console.log(server.listenerCount("custom"), server.emit("custom", 1), server.emit("custom", 2));
console.log(order.splice(0).join());

const f = () => {};
console.log(server.prependListener("z", f) === server, server.eventNames().includes("z"));
console.log(server.listeners("z")[0] === f, server.rawListeners("z").length);
server.on("z", () => {});
server.off("z", f);
console.log(server.listenerCount("z"));
server.removeAllListeners("z");
console.log(server.listenerCount("z"), server.eventNames().includes("z"));

server.prependListener("request", () => order.push("before"));
server.on("request", () => order.push("after"));
server.prependOnceListener("listening", () => order.push("listening"));
server.listen(0, () => {
  order.push("callback");
  const client = http2.connect(`http://localhost:${server.address().port}`);
  const req = client.request();
  req.resume();
  req.on("close", () => {
    client.close();
    server.close(() => console.log(order.join()));
  });
});
