import * as http2 from "node:http2";

// Informational heads before that of the response, and what is refused.
const log = (...parts: any[]) => console.log(...parts);
const plain = (o: any) => JSON.stringify(o);
const trap = (name: string, run: () => any) => {
  try { log(name, run()); } catch (error: any) { log(name, error.name, error.code, error.message); }
};
const calls: any[] = [
  { ":status": 103, link: "</a>; rel=preload", "X-Up": 1 }, { ":status": 100 }, { ":status": 102, list: ["a", "b"] }, { ":status": "103" }, { ":status": 103.7 },
  { ":status": 101 }, { ":status": 99 }, { ":status": 200 }, { ":status": 0 }, { ":status": "x" }, { ":status": true },
  { ":status": "0x67" }, { ":status": "1e2" }, { ":status": " 103 " }, { ":status": ["103"] }, { ":status": ["10", "3"] }, { ":status": "Infinity" },
  { ":path": "/" }, { ":status": 103, connection: "x" }, { ":status": 103, "a b": "1" }, null, [], "x", 5, () => {},
];
const server = http2.createServer();
server.on("stream", (stream: any, headers: any) => {
  // Of the block that has no status, which the client refuses.
  stream.on("error", () => {});
  if (headers[":path"] === "/plain") {
    trap("additionalHeaders", () => stream.additionalHeaders({ "x-early": "1" }));
    log(plain(stream.sentInfoHeaders));
  } else {
    log("sentInfoHeaders", stream.sentInfoHeaders);
    for (const headers of calls) trap(typeof headers === "function" ? "function" : plain(headers), () => stream.additionalHeaders(headers));
    log("sentInfoHeaders", plain(stream.sentInfoHeaders), stream.headersSent, stream.sentHeaders);
  }
  stream.respond({ ":status": 200 });
  trap("after respond", () => stream.additionalHeaders({ ":status": 103 }));
  stream.end("ok");
  stream.on("close", () => trap("after close", () => stream.additionalHeaders({ ":status": 103 })));
});
await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
const client = http2.connect("http://127.0.0.1:" + (server.address() as any).port);
await new Promise((resolve) => client.on("connect", resolve));
for (const path of ["/", "/plain"]) {
  await new Promise<void>((resolve) => {
    const request: any = client.request({ ":path": path });
    request.setEncoding("utf8");
    for (const event of ["headers", "continue", "response"]) request.on(event, (headers: any, flags: any) => { delete headers?.date; log("  c", event, plain(headers), flags); });
    request.on("data", (text: string) => log("  c data", text));
    request.on("error", (error: any) => log("  c error", error.code, error.message));
    request.on("close", () => (log("  c close", request.rstCode), setTimeout(resolve, 20)));
  });
}
client.close();
server.close();
