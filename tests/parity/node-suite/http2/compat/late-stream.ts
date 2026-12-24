// `req.stream` asked for after the body came, and after the answer.
import * as http2 from "node:http2";

const server = http2.createServer((req, res) => {
  setTimeout(() => {
    if (req.url === "/unread") {
      let body = "";
      req.stream.on("data", (chunk) => { body += chunk; });
      req.stream.on("end", () => { console.log("stream read", body); res.end("a"); });
      return;
    }
    req.resume();
    req.on("end", () => {
      res.end("b");
      const stream = req.stream;
      console.log("answered", typeof stream.id);
      stream.on("close", () => console.log("closed", stream.rstCode));
    });
  }, 20);
});
server.listen(0, "127.0.0.1", async () => {
  const client = http2.connect(`http://127.0.0.1:${(server.address() as any).port}`);
  for (const path of ["/unread", "/read"]) {
    await new Promise<void>((resolve) => {
      const req = client.request({ ":method": "POST", ":path": path });
      let body = "";
      req.on("data", (chunk) => { body += chunk; });
      req.on("close", () => setTimeout(() => { console.log("client got", body); resolve(); }, 20));
      req.end("hello");
    });
  }
  client.close();
  server.close();
});
