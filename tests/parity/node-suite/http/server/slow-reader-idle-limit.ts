// The keep-alive limit counts from 'finish': a client that takes the answer slowly is not idle.
import http from "node:http";
import net from "node:net";

for (const body of ["abc", "abcdef"]) {
  const events: string[] = [];
  const server = http.createServer({ keepAliveTimeout: 300, requestTimeout: 0 }, (req, res) => {
    req.on("error", () => {});
    res.on("finish", () => events.push("finish"));
    res.end(Buffer.alloc(30_000_000, 97));
  });
  (server as any).keepAliveTimeoutBuffer = 0;
  server.on("timeout", (socket) => {
    events.push("timeout");
    socket.destroy();
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  const socket = net.connect((server.address() as net.AddressInfo).port, "127.0.0.1");
  socket.on("error", () => {});
  let size = 0;
  socket.on("data", (chunk) => (size += chunk.length)).pause();
  socket.write(`POST / HTTP/1.1\r\nHost: x\r\nContent-Length: 6\r\n\r\n${body}`);
  setTimeout(() => socket.resume(), 1000);
  await new Promise<void>((done) => socket.on("close", () => done()));
  console.log("slow reader", body, events.join(), "all of the answer", size > 30_000_000);
  server.close();
}
