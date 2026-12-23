import * as http from "node:http";
import * as net from "node:net";

const server = http.createServer((req, res) => res.end("ok"));
server.on("close", () => console.log("close"));
server.listen(0, "127.0.0.1", () => {
  const client = net.connect((server.address() as any).port, "127.0.0.1");
  client.write("GET / HTTP/1.1\r\nHost: localhost\r\nConnection: keep-alive\r\n\r\n");
  client.once("data", () => {
    console.log("idle", (server as any)._connections);
    server.close();
    console.log("returned", (server as any)._connections);
    Promise.resolve().then(() => console.log("promise"));
    setImmediate(() => console.log("immediate"));
  });
});
