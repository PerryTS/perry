// What a peer sends right behind its 101, or its 200 to a CONNECT, keeps its order: `head`, then every 'data'.
import http from "node:http";
import net from "node:net";
const words = 75_000;
const body = Buffer.alloc(words * 4);
for (let i = 0; i < words; i++) body.writeUInt32BE(i, i * 4);
const server = net.createServer((c) => {
  c.on("error", () => {});
  c.once("data", (d) => {
    const connect = d.toString("latin1").startsWith("CONNECT");
    c.end(Buffer.concat([Buffer.from(connect ? "HTTP/1.1 200 OK\r\n\r\n" : "HTTP/1.1 101 Switching Protocols\r\nConnection: Upgrade\r\nUpgrade: x\r\n\r\n"), body]));
  });
});
await new Promise<void>((r) => server.listen(0, "127.0.0.1", r));
const port = (server.address() as net.AddressInfo).port;
const receive = (kind: string) => new Promise<boolean>((done, fail) => {
  const req = http.request(kind === "connect" ? { host: "127.0.0.1", port, method: "CONNECT", path: "h:1", headers: { Host: "h:1" } } : { host: "127.0.0.1", port, headers: { Connection: "Upgrade", Upgrade: "x" } });
  req.on("error", fail);
  req.on(kind, (_res: http.IncomingMessage, socket: net.Socket, head: Buffer) => {
    const parts = [head];
    socket.on("data", (d: Buffer) => parts.push(d));
    socket.on("end", () => { socket.end(); done(Buffer.concat(parts).equals(body)); });
  });
  req.end();
});
// Several at once, so that more bytes come between the 'data' listener and its first chunk.
for (const kind of ["connect", "upgrade"]) {
  const ordered = await Promise.all(Array.from({ length: 30 }, () => receive(kind)));
  console.log(kind, ordered.filter(Boolean).length);
}
server.close();
