import * as http2 from "node:http2";

// Whether the writable side finishes before the stream asks for its trailers.
const log = (...parts: any[]) => console.log(...parts);
const big = Buffer.alloc(300_000, 97);
const cases: Record<string, (stream: any) => void> = {
  "/write-end": (s) => { s.write("a", () => log("  s write callback")); s.end(() => log("  s end callback")); },
  "/write-later-end": (s) => { s.write("a", () => log("  s write callback")); setTimeout(() => s.end(), 20); },
  "/write-later-end-data": (s) => { s.write("a", () => log("  s write callback")); setTimeout(() => s.end("b"), 20); },
  "/end-in-callback": (s) => { s.write("a", () => s.end("b")); },
  "/three": (s) => { s.write("a"); s.write("b", () => log("  s write b")); s.end("c", () => log("  s end callback")); },
  "/big": (s) => { s.end(big, () => log("  s end callback")); },
  "/write-big": (s) => { s.write(big, () => log("  s write callback")); s.end(big, () => log("  s end callback")); },
  "/write-big-end": (s) => { s.write(big, () => log("  s write callback")); s.end(() => log("  s end callback")); },
  "/later-only": (s) => { setTimeout(() => s.end(), 20); },
  "/later-data": (s) => { setTimeout(() => s.end("x"), 20); },
};
const server = http2.createServer();
server.on("stream", (stream: any, headers: any) => {
  for (const event of ["finish", "end", "aborted", "close"]) stream.on(event, () => log("  s " + event));
  stream.on("wantTrailers", () => { log("  s wantTrailers", stream.writableFinished); stream.sendTrailers({ "x-t": "1" }); process.nextTick(() => log("  s tick")); Promise.resolve().then(() => log("  s microtask")); });
  stream.respond({}, { waitForTrailers: true });
  cases[headers[":path"]](stream);
});
await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
const client = http2.connect("http://127.0.0.1:" + (server.address() as any).port);
await new Promise((resolve) => client.on("connect", resolve));
for (const path of Object.keys(cases)) for (const method of ["GET", "POST"]) {
  log(path, method);
  await new Promise<void>((resolve) => {
    const request: any = client.request({ ":path": path, ":method": method });
    let length = 0; const own: any[] = [];
    request.on("data", (c: any) => (length += c.length));
    request.on("trailers", () => own.push("trailers"));
    if (method === "POST") setTimeout(() => request.end("body"), 50);
    request.on("close", () => setTimeout(() => (log("  c", length, own.join(), request.rstCode), resolve()), 20));
  });
}
client.close();
server.close();
