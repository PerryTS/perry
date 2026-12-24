// #17792: a CONNECT is the 'connect' listener's; without one its connection closes.
import http from "node:http";
import net from "node:net";

const listen = (server: any) =>
  new Promise<number>((r) => server.listen(0, "127.0.0.1", () => r(server.address().port)));
const text = (socket: any) =>
  new Promise<string>((r) => {
    let all = "";
    socket.on("data", (d: any) => (all += d));
    socket.on("end", () => r(all));
    socket.on("close", () => r(all));
  });

// The server without a 'connect' listener closes; with one it hands over bytes that came with the head.
const say = (port: number, bytes: string) =>
  new Promise<string>((r) => {
    const s = net.connect(port, "127.0.0.1", () => s.write(bytes));
    s.on("error", () => {});
    text(s).then(r);
  });
{
  const server = http.createServer((req, res) => { console.log("request event", req.method); res.end("x"); });
  server.on("upgrade", () => console.log("upgrade event"));
  const port = await listen(server);
  console.log("no listener", JSON.stringify(await say(port, "CONNECT a.test:443 HTTP/1.1\r\nHost: a.test\r\n\r\n")));
  server.once("connect", (req, socket, head) => {
    console.log("listener", req.url, String(head), req.headers.upgrade);
    socket.end("HTTP/1.1 200 OK\r\n\r\nbye");
  });
  console.log("once", server.listenerCount("connect"), JSON.stringify(await say(port, "CONNECT a.test:443 HTTP/1.1\r\nHost: a.test\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Key: a\r\n\r\nearly")), server.listenerCount("connect"));
  console.log("again", JSON.stringify(await say(port, "CONNECT a.test:443 HTTP/1.1\r\nHost: a.test\r\n\r\n")));
  server.on("connect", (req, socket) => { console.log("old", req.httpVersion, req.url); socket.end(); });
  console.log("1.0", JSON.stringify(await say(port, "CONNECT a.test:443 HTTP/1.0\r\n\r\n")));
  console.log("after a request", (await say(port, "GET / HTTP/1.1\r\nHost: a\r\n\r\nCONNECT b.test:1 HTTP/1.1\r\nHost: b\r\n\r\n")).split("\r\n")[0]);
  server.close();
}
process.exit(0);
