import http2 from "node:http2";

// `respond()` ends the stream itself when the response has no body: by status,
// for a HEAD request, or with `endStream`. A stream nobody ends stays open.
const answers: Record<string, (stream: any) => void> = {
  "/no-content": (stream) => stream.respond({ ":status": 204 }),
  "/not-modified": (stream) => stream.respond({ ":status": 304 }),
  "/end-stream": (stream) => stream.respond({ ":status": 200, "x-a": "b" }, { endStream: true }),
  "/head": (stream) => stream.respond({ ":status": 200 }),
  "/unanswered": () => {},
};
const server = http2.createServer().on("stream", (stream, headers) => {
  answers[headers[":path"] as string](stream);
});
server.listen(0, "127.0.0.1", () => {
  const client = http2.connect("http://127.0.0.1:" + (server.address() as any).port);
  const got: Record<string, string[]> = {};
  for (const path of Object.keys(answers)) {
    const events: string[] = (got[path] = []);
    const method = path === "/head" ? "HEAD" : "GET";
    const stream = client.request({ ":path": path, ":method": method });
    stream.on("response", (headers) => events.push("status " + headers[":status"]));
    stream.on("data", () => events.push("data"));
    stream.on("end", () => events.push("end"));
    stream.end();
  }
  setTimeout(() => {
    for (const path of Object.keys(got)) console.log(path, got[path].join());
    client.destroy();
    server.close();
  }, 150);
});
