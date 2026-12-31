// Every byte of a session starts its timeout again.
import * as http2 from "node:http2";

const server = http2.createServer();
server.setTimeout(400);
server.on("stream", (stream) => {
  stream.respond();
  let left = 10;
  const timer = setInterval(() => {
    stream.write("x");
    if (--left === 0) { clearInterval(timer); stream.end(); }
  }, 100);
});
server.on("session", (session) => session.on("close", () => server.close(() => console.log("closed"))));
server.listen(0, () => {
  const client = http2.connect(`http://localhost:${(server.address() as any).port}`);
  const req = client.request();
  let length = 0;
  req.on("data", (chunk) => { length += chunk.length; });
  req.on("end", () => console.log("whole answer", length));
});
