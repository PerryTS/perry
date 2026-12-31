import * as http from "node:http";
import * as net from "node:net";

// Half of a surrogate pair leaves as EF BF BD, wherever the text is sent.
const HALF = "a" + String.fromCharCode(0xd83d) + "b";
const SECOND = "é" + String.fromCharCode(0xde00);
const routes: Record<string, (response: http.ServerResponse) => void> = {
  "/end": (response) => response.end(HALF),
  "/utf8": (response) => response.end(HALF, "utf8"),
  "/latin1": (response) => response.end(HALF, "latin1"),
  "/write": (response) => {
    response.write(HALF);
    response.write(SECOND);
    response.end(HALF);
  },
  "/head": (response) => {
    response.writeHead(200, { "content-length": Buffer.byteLength(HALF) });
    response.end(HALF);
  },
  "/cork": (response) => {
    response.cork();
    response.write(HALF);
    response.write(SECOND);
    response.uncork();
    response.end();
  },
  // A pair in two chunks is two halves, and a whole pair stays one character.
  "/split": (response) => {
    const pair = "x\u{1f600}y";
    response.write(pair.slice(0, 2));
    response.write(pair.slice(2));
    response.end(pair);
  },
  "/json": (response) => {
    response.setHeader("content-type", "application/json");
    response.end(JSON.stringify({ HALF }) + HALF);
  },
};

function ask(port: number, path: string): Promise<string> {
  return new Promise((done) => {
    const socket = net.connect(port, "127.0.0.1", () => {
      socket.write(`GET ${path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n`);
    });
    let text = "";
    socket.setEncoding("latin1");
    socket.on("data", (data) => (text += data));
    socket.on("close", () => done(text.replace(/Date: [^\r]*\r\n/, "")));
  });
}

const server = http.createServer((request, response) => routes[request.url!](response));
await new Promise<void>((listening) => server.listen(0, "127.0.0.1", () => listening()));
const port = (server.address() as net.AddressInfo).port;
for (const path of Object.keys(routes)) console.log(path, JSON.stringify(await ask(port, path)));
server.close();
