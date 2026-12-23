import http2 from "node:http2";

// `respond()` sends its headers at once: a client that waits for them before it
// goes on must not stall, however long the body takes.
const server = http2.createServer();
let answering: any;
server.on("stream", (stream) => {
  answering = stream;
  stream.respond({ ":status": 200, "x-ready": "yes" });
  console.log("sent", stream.headersSent, stream.closed);
  try {
    stream.respond();
  } catch (error: any) {
    console.log(error.code);
  }
});
server.listen(0, "127.0.0.1", () => {
  const client = http2.connect("http://127.0.0.1:" + (server.address() as any).port);
  const request = client.request({ ":path": "/" });
  request.setEncoding("utf8");
  request.on("response", (headers) => {
    console.log("response", headers[":status"], headers["x-ready"]);
    setTimeout(() => answering.write("first "), 20);
    setTimeout(() => answering.end("last"), 40);
  });
  let text = "";
  request.on("data", (chunk) => (text += chunk));
  request.on("end", () => {
    console.log("end", text);
    client.close();
    server.close();
  });
  request.end();
});
