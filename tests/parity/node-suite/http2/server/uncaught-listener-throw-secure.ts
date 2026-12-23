import http2 from "node:http2";
import https from "node:https";
import tls from "node:tls";
import { readFileSync } from "node:fs";

// The secure server, over HTTP/2 and over HTTP/1.1 (`allowHTTP1`), where a throw
// also stops the parser of that connection.
process.on("uncaughtException", (error: any) => console.log("caught", error.message));
void https.request;
const dir = "tests/parity/node-suite/tls/fixtures/";
const key = readFileSync(dir + "localhost-key.pem");
const cert = readFileSync(dir + "localhost-cert.pem");
const wait = (ms: number) => new Promise((done) => setTimeout(done, ms));
const listen = (server: any) => new Promise<void>((done) => server.listen(0, "127.0.0.1", () => done()));

const server = http2.createSecureServer({ key, cert, allowHTTP1: true }, (req: any, res: any) => {
  console.log("request", req.httpVersion, req.url);
  if (req.url === "/ok") return void res.end("ok");
  if (req.url === "/answered") res.end("answered");
  if (req.url === "/late") setTimeout(() => res.end("late"), 20);
  if (req.url === "/body") {
    req.on("data", (chunk: any) => {
      throw new Error("on " + chunk);
    });
    req.on("end", () => console.log("end"));
    return;
  }
  throw new Error("in " + req.url);
});
await listen(server);
const port = (server.address() as any).port;

const client = http2.connect("https://127.0.0.1:" + port, { ca: cert, servername: "localhost" });
client.on("error", (e: any) => console.log(e.code));
for (const path of ["/throw", "/answered", "/late", "/ok"]) {
  const got: string[] = [];
  const stream = client.request({ ":path": path });
  stream.setEncoding("utf8");
  stream.on("response", (headers: any) => got.push("status " + headers[":status"]));
  stream.on("data", (chunk: any) => got.push(chunk));
  stream.on("end", () => got.push("end"));
  stream.end();
  await wait(100);
  console.log("h2", path, JSON.stringify(got));
}
client.destroy();

const get = (path: string) => `GET ${path} HTTP/1.1\r\nHost: a\r\n\r\n`;
const post = "POST /body HTTP/1.1\r\nHost: a\r\nContent-Length: 6\r\n\r\n";
for (const chunks of [
  [get("/throw"), get("/ok")],
  [get("/answered"), get("/ok")],
  [get("/late"), get("/ok")],
  [get("/answered") + get("/ok")],
  [post, "abc", "def"],
  [get("/ok"), get("/ok")],
]) {
  let got = "";
  const socket = tls.connect({ port, host: "127.0.0.1", ca: cert, servername: "localhost", ALPNProtocols: ["http/1.1"] });
  socket.on("data", (chunk) => (got += chunk));
  socket.on("error", () => {});
  socket.on("close", () => console.log("closed"));
  await new Promise((done) => socket.once("secureConnect", done));
  for (const chunk of chunks) {
    socket.write(chunk);
    await wait(80);
  }
  const lines = got.split("\r\n").filter((line) => !/^(Date|Content-Length|Keep-Alive):/.test(line));
  console.log("h1", JSON.stringify(lines));
  socket.destroy();
  await wait(20);
}
server.close();
