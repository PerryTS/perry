// The listeners of a ClientRequest: a `once` wrapper fires once and does so
// even when it is no longer registered, every listener has the request as its
// `this`, and one put first runs before the callback of the constructor.
import * as http from "node:http";

const server = http.createServer((_request, response) => response.end("ok"));
await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
const { port } = server.address() as any;
const host = "127.0.0.1";
const closed = (request: any) =>
  new Promise<void>((done) => request.on("close", done).end());

{
  const request: any = http.request({ port, host }, (response) => response.resume());
  let calls = 0;
  const callback = function (this: any, value?: number) {
    calls++;
    console.log("fired", this === request, value);
  };
  request.once("removed", callback);
  const [removed] = request.rawListeners("removed");
  request.removeListener("removed", callback);
  removed.call(request, 1);
  removed.call(request, 2);
  console.log("removed", calls);
  request.once("emitted", callback);
  const [emitted] = request.rawListeners("emitted");
  request.emit("emitted", 3);
  emitted.call(request, 4);
  console.log("emitted", calls);
  request.once("finish", callback);
  const [finish] = request.rawListeners("finish");
  await closed(request);
  finish.call(request, 5);
  console.log("delivered", calls);
}
{
  const seen: string[] = [];
  const request: any = http.request({ port, host }, function (this: any, response) {
    seen.push(`constructor ${this === request}`);
    response.resume();
  });
  for (const event of ["socket", "finish", "response", "close"]) {
    request.prependOnceListener(event, function (this: any) {
      seen.push(`${event} once ${this === request}`);
    });
    request.on(event, function (this: any) {
      seen.push(`${event} on ${this === request}`);
    });
  }
  await closed(request);
  console.log(seen.join("\n"));
  const refused: any = http.request({ port: 1, host });
  refused.on("error", function (this: any) {
    console.log("error", this === refused);
  });
  await closed(refused);
}
{
  const order: string[] = [];
  const constructor = (response: any) => {
    order.push("constructor");
    response.resume();
  };
  const first = () => order.push("first");
  const last = () => order.push("last");
  const top = () => order.push("top");
  const names = (listeners: any[]) =>
    listeners.map((f) => ["constructor", "first", "last", "top"][[constructor, first, last, top].indexOf(f)]);
  const request: any = http.request({ port, host }, constructor);
  request.prependOnceListener("response", first);
  request.on("response", last);
  request.prependListener("response", top);
  console.log(names(request.listeners("response")), request.listenerCount("response"));
  console.log(names(request.rawListeners("response").map((f: any) => f.listener ?? f)));
  await closed(request);
  console.log(order, request.listenerCount("response"));

  const without: any = http.request({ port, host }, constructor);
  without.removeListener("response", constructor);
  console.log("removed", without.listenerCount("response"));
  without.on("response", (response: any) => response.resume());
  order.length = 0;
  await closed(without);
  console.log(order);
}
server.close();
