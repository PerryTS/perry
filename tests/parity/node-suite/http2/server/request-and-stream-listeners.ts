import http2 from "node:http2";

// Both listeners see the one exchange. Each request ends with its own stream,
// answered or cancelled, while the session and its other streams go on.
const server = http2.createServer();
const closed: Record<string, number> = { request: 0, response: 0, stream: 0 };
const bodies: Record<string, number> = {};
let session: any;
server.on("request", (request, response) => {
  let text = "";
  request.on("data", (chunk) => (text += chunk));
  request.on("end", () => (bodies["request " + text] = (bodies["request " + text] ?? 0) + 1));
  request.on("close", () => closed.request++);
  response.on("close", () => closed.response++);
});
server.on("stream", (stream: any, headers) => {
  session = stream.session;
  let text = "";
  stream.on("error", () => {});
  stream.on("close", () => closed.stream++);
  stream.on("data", (chunk: any) => (text += chunk));
  stream.on("end", () => {
    bodies["stream " + text] = (bodies["stream " + text] ?? 0) + 1;
    stream.respond({ ":status": 200 });
    if (headers[":path"] === "/answer") stream.end("ok");
  });
});
server.listen(0, "127.0.0.1", async () => {
  const client = http2.connect("http://127.0.0.1:" + (server.address() as any).port);
  const run = (path: string) =>
    new Promise<string>((resolve) => {
      const request = client.request({ ":path": path, ":method": "POST" });
      let text = "";
      request.on("error", () => {});
      request.on("response", () => path === "/cancel" && request.close(http2.constants.NGHTTP2_CANCEL));
      request.on("data", (chunk) => (text += chunk));
      request.on("close", () => resolve(text));
      request.end("body");
    });
  let answered = 0;
  for (let i = 0; i < 20; i++) {
    const got = await Promise.all([run("/answer"), run("/cancel"), run("/answer")]);
    answered += got.filter((text) => text === "ok").length;
  }
  await new Promise((resolve) => setTimeout(resolve, 50));
  console.log("answered", answered, "session open", !session.closed);
  console.log(closed, bodies["request body"], bodies["stream body"]);
  client.close();
  server.close();
});
