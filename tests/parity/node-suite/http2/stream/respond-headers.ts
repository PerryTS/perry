import http2 from "node:http2";

// `respond()` checks its status, headers and options before it sends anything,
// so the program can answer again.
const calls: any[][] = [
  ...[99, 100, 199, 600, 1000, -1, true, 0, NaN, 200.7, "201", "x", "", null].map((status) => [{ ":status": status }]),
  [], [undefined, undefined], [null], ["x"], [3],
  [["x-a", "1", ":status", 202]],
  [{}, "x"], [{}, null], [{}, 3], [{}, []],
  [{ ":path": "/" }], [{ connection: "close" }], [{ te: "gzip" }], [{ "a b": "1" }],
  [{ "x-list": ["a"], "set-cookie": ["c=1"], "X-Up": 1, "x-off": undefined }],
  [{ ":status": 204 }], [{ ":status": 299 }, { endStream: true }],
];
const server = http2.createServer().on("stream", (stream: any, headers: any) => {
  const args = calls[Number(headers[":path"].slice(1))];
  stream.on("error", () => {});
  console.log("  before", stream.headersSent);
  try {
    console.log("  respond", stream.respond(...args), stream.headersSent, stream.sentHeaders[":status"]);
  } catch (error: any) {
    console.log("  respond", error.name, error.code, error.message, stream.headersSent);
    stream.respond({ ":status": 201 });
  }
  if (![204, 299].includes(stream.sentHeaders[":status"])) stream.end("ok");
});
await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
const client = http2.connect("http://127.0.0.1:" + (server.address() as any).port);
for (const index of calls.keys()) {
  console.log(index, JSON.stringify(calls[index]));
  await new Promise<void>((resolve) => {
    const request = client.request({ ":path": "/" + index });
    let text = "";
    request.on("response", (headers: any) => {
      console.log("  status", headers[":status"], headers["x-a"], headers["x-list"], String(headers["set-cookie"]), headers["x-up"], headers["x-off"]);
    });
    request.on("data", (chunk) => (text += chunk));
    request.on("close", () => (console.log("  answer", text), resolve()));
  });
}
client.close();
server.close();
