import * as http2 from "node:http2";

// The order of a response that waits for its trailers, on both sides.
const log = (...parts: any[]) => console.log(...parts);
const trap = (name: string, run: () => any) => {
  try { log(name, run()); } catch (error: any) { log(name, error.name, error.code, error.message); }
};
const plain = (o: any) => JSON.stringify(o);
const cases: Record<string, (stream: any) => void> = {
  "/data": (stream) => {
    stream.respond({ ":status": 200 }, { waitForTrailers: true });
    stream.on("wantTrailers", () => {
      log("  s wantTrailers", stream.writableFinished, stream.sentTrailers);
      log("  s sendTrailers", stream.sendTrailers({ "X-T": "1", list: ["a", "b"], n: 5 }));
      log("  s sentTrailers", plain(stream.sentTrailers));
      trap("  s again", () => stream.sendTrailers({ a: "2" }));
    });
    trap("  s early", () => stream.sendTrailers({ a: "0" }));
    stream.write("bo");
    stream.end("dy", () => log("  s end callback"));
  },
  "/empty": (stream) => {
    stream.respond({}, { waitForTrailers: true });
    stream.on("wantTrailers", () => { log("  s wantTrailers"); stream.sendTrailers({ "x-t": "2" }); });
    stream.end();
  },
  "/nobody": (stream) => {
    stream.respond({}, { waitForTrailers: true });
    stream.end("nobody asks");
  },
  "/none": (stream) => {
    stream.respond({}, { waitForTrailers: true });
    stream.on("wantTrailers", () => { log("  s wantTrailers"); stream.sendTrailers({}); });
    stream.end("empty trailers");
  },
  "/later": (stream) => {
    stream.respond({}, { waitForTrailers: true });
    stream.on("wantTrailers", () => { log("  s wantTrailers"); setTimeout(() => { log("  s now"); stream.sendTrailers({ "x-t": "3" }); }, 30); });
    stream.end("later");
  },
  "/ended": (stream) => {
    stream.on("wantTrailers", () => log("  s wantTrailers"));
    stream.respond({}, { waitForTrailers: true, endStream: true });
  },
  "/204": (stream) => {
    stream.on("wantTrailers", () => { log("  s wantTrailers"); stream.sendTrailers({ "x-t": "4" }); });
    stream.respond({ ":status": 204 }, { waitForTrailers: true });
  },
  "/head": (stream) => {
    stream.on("wantTrailers", () => { log("  s wantTrailers"); stream.sendTrailers({ "x-t": "5" }); });
    stream.respond({}, { waitForTrailers: true });
  },
  "/plain": (stream) => {
    stream.on("wantTrailers", () => log("  s wantTrailers"));
    stream.respond({});
    stream.end("plain");
    setImmediate(() => trap("  s sendTrailers", () => stream.sendTrailers({ a: "1" })));
  },
  "/bad": (stream) => {
    stream.respond({}, { waitForTrailers: 1 });
    stream.on("wantTrailers", () => {
      for (const [name, value] of [["null", null], ["array", []], ["string", "x"], ["function", () => {}], ["pseudo", { ":status": 200 }], ["connection", { connection: "x" }], ["token", { "a b": "1" }], ["twice", { "content-type": ["a", "b"] }]] as any) {
        trap("  s " + name, () => stream.sendTrailers(value));
        log("  s sent", plain(stream.sentTrailers));
      }
      trap("  s good", () => stream.sendTrailers({ "x-t": "6" }));
    });
    stream.end("bad");
  },
  "/close": (stream) => {
    stream.respond({}, { waitForTrailers: true });
    stream.on("wantTrailers", () => { log("  s wantTrailers"); stream.close(); trap("  s sendTrailers", () => stream.sendTrailers({ a: "1" })); });
    stream.end("close");
  },
  "/destroy": (stream) => {
    stream.respond({}, { waitForTrailers: true });
    stream.on("wantTrailers", () => { log("  s wantTrailers"); stream.sendTrailers({ a: "1" }); stream.destroy(); });
    stream.end("destroy");
  },
};
const server = http2.createServer();
server.on("stream", (stream: any, headers: any) => {
  for (const event of ["finish", "end", "aborted", "close"]) stream.on(event, () => {
    // The order in a response that does not wait is not for this case.
    if (!["/head", "/plain"].includes(headers[":path"])) log("  s " + event);
  });
  stream.on("error", (error: any) => log("  s error", error.code, error.message));
  cases[headers[":path"]](stream);
});
await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
const client = http2.connect("http://127.0.0.1:" + (server.address() as any).port);
await new Promise((resolve) => client.on("connect", resolve));
for (const path of Object.keys(cases)) {
  log(path);
  await new Promise<void>((resolve) => {
    const request: any = client.request({ ":path": path, ":method": path === "/head" ? "HEAD" : "GET" });
    const own: string[] = [];
    request.setEncoding("utf8");
    request.on("response", (headers: any, flags: number) => own.push("  c response " + headers[":status"] + " " + flags));
    request.on("data", (text: string) => own.push("  c data " + text));
    request.on("trailers", (headers: any, flags: number, raw: any) => own.push("  c trailers " + plain(headers) + " " + flags + " " + plain(raw)));
    for (const event of ["end", "close"]) request.on(event, () => own.push("  c " + event + " " + request.rstCode));
    request.on("error", (error: any) => own.push("  c error " + error.code + " " + error.message));
    request.on("close", () => setTimeout(() => { for (const line of own) log(line); resolve(); }, 20));
  });
}
client.close();
server.close();
