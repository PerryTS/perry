// 'finish' once, then 'close' once; a client that leaves in the middle of an
// answer brings 'close' without 'finish'.
import http from "node:http";
import { connect } from "node:net";
const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
const seen: Record<string, string[]> = {};
const server = http.createServer((req, res) => {
  const log: string[] = (seen[req.url!] = []);
  for (const name of ["finish", "close"]) res.on(name, () => log.push(name + (res.writableEnded ? " ended" : "")));
  if (req.url === "/now") res.end("a");
  else if (req.url === "/later") setTimeout(() => res.end("a"), 5);
  else if (req.url === "/parts") { res.write("a"); setTimeout(() => res.end("b"), 5); }
  else res.write("begun");
});
await new Promise<void>((r) => server.listen(0, "127.0.0.1", () => r()));
const port = (server.address() as any).port;
const socket = connect(port, "127.0.0.1"); let got = "";
socket.on("error", () => {}); socket.on("data", (d) => (got += d));
for (const url of ["/now", "/later", "/parts", "/left"]) { socket.write(`GET ${url} HTTP/1.1\r\nHost: x\r\n\r\n`); await wait(60); }
socket.destroy(); await wait(60);
console.log(got.split("HTTP/1.1 200").length - 1, JSON.stringify(seen));
server.close();
