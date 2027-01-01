import http2 from "node:http2";
import { EventEmitter } from "node:events";

// A listener that the inherited `on` adds hears the stream, and starts no flow
// by itself. One that the prototype of EventEmitter adds or removes counts for
// the next piece too.
const on = EventEmitter.prototype.on;
const off = EventEmitter.prototype.removeListener;
const server: any = http2.createServer();
server.on("stream", (stream: any, headers: any) => {
  if (headers[":path"] === "/echo") {
    const heard: string[] = [];
    on.call(stream, "data", (piece: any) => heard.push(String(piece)));
    on.call(stream, "end", () => stream.end(heard.join("")));
    stream.respond({ ":status": 200 });
    stream.resume();
    return;
  }
  stream.respond({ ":status": 200 });
  stream.end("answer");
});

function run(client: any, name: string, path: string, listen: (request: any, log: string[]) => void, body?: string) {
  return new Promise<void>((done) => {
    const request = client.request({ ":path": path, ":method": body ? "POST" : "GET" });
    const log: string[] = [];
    listen(request, log);
    console.log(name, request.listenerCount("data"), request.listenerCount("end"), request.listenerCount("readable"));
    on.call(request, "close", () => {
      console.log(name, log.join(", "));
      done();
    });
    request.end(body);
  });
}

server.listen(0, "127.0.0.1", async () => {
  const client = http2.connect(`http://127.0.0.1:${server.address().port}`);
  await run(client, "resumed", "/", (request, log) => {
    on.call(request, "data", (piece: any) => log.push(`data ${piece}`));
    on.call(request, "end", () => log.push("end"));
    request.resume();
  });
  await run(client, "echo", "/echo", (request, log) => {
    on.call(request, "data", (piece: any) => log.push(`data ${piece}`));
    request.resume();
  }, "to the server and back");
  await run(client, "readable", "/", (request, log) => {
    on.call(request, "end", () => log.push("end"));
    request.on("readable", () => {
      for (let piece = request.read(); piece !== null; piece = request.read()) log.push(`read ${piece}`);
    });
  });
  await run(client, "removed", "/", (request, log) => {
    const gone = () => log.push("gone");
    request.on("data", gone);
    off.call(request, "data", gone);
    on.call(request, "end", () => log.push("end"));
  });
  await run(client, "once", "/", (request, log) => {
    EventEmitter.prototype.once.call(request, "data", (piece: any) => log.push(`once ${piece}`));
    EventEmitter.prototype.prependListener.call(request, "data", () => log.push("first"));
    request.on("data", () => log.push("last"));
  });
  client.close();
  server.close();
});
