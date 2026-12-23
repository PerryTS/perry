import http2 from "node:http2";

// `removeListener()` and `off()` find an `on()` and a `once()` listener of
// every event of a server stream, whichever object emits it. `f` is added
// three times and removed twice, so it runs once.
const server = http2.createServer();
server.on("stream", (stream: any) => {
  const log: string[] = [];
  for (const event of ["data", "end", "drain", "finish", "error", "close"]) {
    const removed = () => log.push(`${event}: a removed listener ran`);
    const f = () => log.push(event);
    stream.on(event, removed);
    stream.removeListener(event, removed);
    stream.once(event, removed);
    stream.off(event, removed);
    stream.on(event, f);
    stream.once(event, f);
    stream.on(event, f);
    stream.off(event, f);
    stream.removeListener(event, f);
  }
  stream.on("drain", () => stream.end());
  stream.on("close", () => setImmediate(() => console.log(log.sort().join("\n"))));
  stream.respond({ ":status": 200 });
  console.log("below", stream.write(Buffer.alloc(300_000, "a")));
});
server.listen(0, "127.0.0.1", () => {
  const client = http2.connect("http://127.0.0.1:" + (server.address() as any).port);
  const request = client.request({ ":path": "/", ":method": "POST" });
  let bytes = 0;
  request.on("data", (chunk) => (bytes += chunk.length));
  request.on("close", () => {
    console.log("received", bytes);
    client.close();
    server.close();
  });
  request.end("body");
});
