import http2 from "node:http2";

// The listener methods of a server: `once` wrappers, the events about
// listeners, the limit and the refusals.
const server: any = http2.createServer();
const plain = () => {};

server.once("one", plain);
const raw = server.rawListeners("one");
console.log(raw.length, raw[0] === plain, raw[0].listener === plain);
console.log(server.listeners("one")[0] === plain, server.rawListeners("one")[0] === raw[0]);
raw[0]();
console.log("left after the wrapper ran", server.listenerCount("one"));

server.on("two", plain);
console.log(server.rawListeners("two")[0] === plain);

server.once("three", function (this: unknown, ...args: unknown[]) {
  console.log("three", this === server, args);
});
server.rawListeners("three")[0].call(server, 1, 2, 3, 4);
console.log(server.emit("three"));

console.log(server.getMaxListeners(), server.setMaxListeners(3) === server, server.getMaxListeners());

const told = (change: string) => (event: string, listener: unknown) =>
  console.log(change, event, listener === plain, server.listenerCount(event));
server.on("newListener", told("new"));
server.on("removeListener", told("removed"));
server.on("four", plain);
server.prependListener("four", plain);
server.once("five", plain);
server.off("four", plain);
server.off("four", () => {});
server.emit("five");
server.on("four", plain);
server.removeAllListeners("four");
server.setTimeout(0, plain);
server.removeAllListeners("removeListener");
server.removeAllListeners("newListener");

for (const [method, listener] of [["on", 5], ["once", undefined], ["off", null], ["prependListener", "x"]]) {
  try {
    server[method as string]("six", listener);
    console.log(method, "accepted");
  } catch (error: any) {
    console.log(method, error.code, error.message);
  }
}
console.log(server.listenerCount("six"));

const handled = http2.createServer(plain);
console.log(handled.listeners("request")[0] === plain, handled.listenerCount("request"));
handled.removeAllListeners("request");
console.log(handled.listenerCount("request"));
