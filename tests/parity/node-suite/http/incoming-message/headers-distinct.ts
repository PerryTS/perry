// `headersDistinct` / `trailersDistinct` of a server request come from its raw
// lists, with or without a body and after the response ended.
import { createServer, type IncomingMessage } from "node:http";
import { connect, type AddressInfo } from "node:net";

const show = (req: IncomingMessage) => {
  console.log(req.method, JSON.stringify(req.headersDistinct), JSON.stringify(req.trailersDistinct));
  console.log("  host", req.headersDistinct.host, "missing", req.headersDistinct["x-none"]);
  console.log("  prototype", Object.getPrototypeOf(req.headersDistinct), Object.keys(req.headers).join());
};

const server = createServer((req, res) => {
  show(req);
  req.resume();
  req.on("end", () => {
    res.writeHead(200, { "content-length": "2" });
    res.end("ok");
    show(req);
  });
});
await new Promise<void>((r) => server.listen(0, "127.0.0.1", r));
const port = (server.address() as AddressInfo).port;

const head = "Host: a\r\nX-One: 1\r\nx-one: 2\r\nCookie: a=1\r\ncookie: b=2\r\nConnection: close\r\n";
for (const request of [
  `GET / HTTP/1.1\r\n${head}\r\n`,
  `POST / HTTP/1.1\r\n${head}Content-Length: 2\r\n\r\nhi`,
]) {
  const socket = connect(port, "127.0.0.1");
  socket.resume();
  socket.write(request);
  await new Promise<void>((r) => socket.once("close", () => r()));
}
server.close();
