// `writeContinue()` and `writeProcessing()` throw once the head was sent, and
// call back before it.
import * as http from "node:http";
import * as net from "node:net";
import { once } from "node:events";

const attempt = (name: string, act: () => void) => {
  try {
    act();
    console.log(name, "sent");
  } catch (error: any) {
    console.log(name, error.name, error.code, error.message);
  }
};
const before: Record<string, (res: any) => void> = {
  "/none": () => {},
  "/set": (res) => res.setHeader("a", "b"),
  "/head": (res) => res.writeHead(200),
  "/flush": (res) => res.flushHeaders(),
  "/write": (res) => res.write("a"),
  "/end": (res) => res.end("a"),
};
const answer = (req: any, res: any) => {
  before[req.url](res);
  attempt("continue", () => res.writeContinue(() => console.log("continue called")));
  attempt("processing", () => res.writeProcessing(() => console.log("processing called")));
  if (req.url !== "/end") res.end("x");
};
const server = http.createServer(answer);
server.on("checkContinue", answer);
await once(server.listen(0, "127.0.0.1"), "listening");
const port = (server.address() as any).port;
for (const path of [...Object.keys(before), "/head expect"]) {
  const [url, expect] = path.split(" ");
  const socket = net.connect(port, "127.0.0.1");
  socket.write(`GET ${url} HTTP/1.1\r\nHost: a\r\n${expect ? "Expect: 100-continue\r\n" : ""}Connection: close\r\n\r\n`);
  let wire = "";
  socket.on("data", (data) => { wire += data; });
  await once(socket, "close");
  console.log(path, wire.match(/HTTP\/1\.1 .*/g)!.map((line) => line.trim()).join());
}
server.close();
