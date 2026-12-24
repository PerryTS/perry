// The EventEmitter methods of a ClientRequest exist as values and as calls.
import http from "node:http";

const server = http.createServer((_request, response) => response.end("ok"));
await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
const { port } = server.address() as any;

const typed = http.request({ host: "127.0.0.1", port });
const request: any = typed;
console.log(typeof typed.rawListeners, typeof typed.listeners, typeof typed.emit);
for (const name of ["rawListeners", "listeners", "emit", "prependOnceListener"])
  console.log(name, typeof request[name], name in request);

const calls: string[] = [];
const kept = () => calls.push("kept");
const once = () => calls.push("once");
const first = () => calls.push("first");
request.on("custom", kept);
request.once("custom", once);
console.log(request.prependOnceListener("custom", first) === request);
console.log(
  request.listeners("custom").map((f: any) => [first, kept, once].indexOf(f)),
  request.rawListeners("custom").map((f: any) => f.listener?.name),
);
const { rawListeners } = request;
console.log(rawListeners.call(request, "custom").length);
console.log(request.emit("custom"), request.emit("custom"), calls);
console.log(request.rawListeners("custom").length, request.emit("none"));
console.log(request.rawListeners("none"));

request.on("response", (response: any) => {
  response.resume();
  response.on("end", () => server.close());
});
request.end();
