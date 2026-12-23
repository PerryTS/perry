import http2 from "node:http2";

// A request answered as soon as it arrives still reads its body first: the
// callback and `'finish'` of `end()` follow the request's `'end'`.
const server = http2.createServer((request, response) => {
  request.on("data", (chunk) => console.log("data", String(chunk)));
  request.on("end", () => console.log("request end"));
  request.prependOnceListener("end", () => console.log("request end, prepended"));
  response.end("ok", () => console.log("callback"));
  response.on("finish", () => console.log("finish"));
  response.on("close", () => {
    console.log("response close");
    server.close();
    client.close();
  });
  console.log("returned");
  process.nextTick(() => console.log("tick"));
});
let client: http2.ClientHttp2Session;
server.listen(0, "127.0.0.1", () => {
  client = http2.connect("http://127.0.0.1:" + (server.address() as any).port);
  const request = client.request({ ":path": "/", ":method": "POST" });
  request.resume();
  request.end("body");
});
