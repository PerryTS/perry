// Nobody listens for the errors of a session, and the server serves on.
import * as http2 from "node:http2";
import * as net from "node:net";

const server = http2.createServer((_, res) => res.end("ok"));
server.listen(0, "127.0.0.1", () => {
  const { port } = server.address() as net.AddressInfo;
  const bad = net.connect(port, "127.0.0.1", () => bad.write("GET / HTTP/1.1\r\n\r\nxxxxxxxxxxxxxxxx"));
  bad.on("error", () => {});
  bad.resume();
  bad.on("close", () => {
    const client = http2.connect(`http://127.0.0.1:${port}`);
    const req = client.request();
    req.setEncoding("utf8");
    req.on("data", (text) => console.log(text));
    req.on("close", () => {
      client.close();
      server.close(() => console.log("closed"));
    });
  });
});
