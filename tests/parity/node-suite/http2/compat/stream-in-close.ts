// A handler that first asks for `req.stream` while its response ends, or after
// it did, still hears `'finish'` and `'close'` once.
import * as http2 from "node:http2";

let events: string[] = [];
const server = http2.createServer((req, res) => {
  const look = () => events.push(typeof req.stream);
  res.on("finish", () => { if (events.push("finish") === 1 && req.url === "/finish") look(); });
  res.on("close", () => { if (events.push("close") === 2 && req.url === "/close") look(); });
  if (req.url === "/callback") return void res.end("ok", look);
  if (req.url === "/late") return void setTimeout(() => { res.end("ok"); look(); }, 5);
  res.end("ok");
});
server.listen(0, "127.0.0.1", async () => {
  const client = http2.connect(`http://127.0.0.1:${(server.address() as any).port}`);
  for (const path of ["/none", "/finish", "/close", "/callback", "/late"]) {
    events = [];
    await new Promise<void>((resolve) => {
      const req = client.request({ ":path": path });
      req.resume();
      req.on("close", () => setTimeout(resolve, 50));
    });
    console.log(path, events.sort().join());
  }
  client.close();
  server.close();
});
