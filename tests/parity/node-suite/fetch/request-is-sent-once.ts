// A request whose connection breaks before the response is not sent again.
import * as net from "node:net";
import { once } from "node:events";

let heads: string[] = [];
const server = net.createServer((socket) => {
  let served = 0;
  socket.on("error", () => {});
  socket.on("data", (data) => {
    const line = data.toString("latin1").split("\r\n")[0];
    if (!/^[A-Z]+ \//.test(line)) return;
    if (line.includes("/ok")) {
      served++;
      socket.write("HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok");
      return;
    }
    heads.push(`${line.split(" ")[0]} after ${served}`);
    if (line.includes("/reset")) socket.resetAndDestroy();
    else if (line.includes("/half")) socket.end("HTTP/1.1 200 OK\r\nConte");
    else socket.destroy();
  });
});
await once(server.listen(0, "127.0.0.1"), "listening");
const base = `http://127.0.0.1:${(server.address() as any).port}`;
const stream = () => new ReadableStream({
  start(controller) {
    controller.enqueue(new TextEncoder().encode("abc"));
    controller.close();
  },
});

for (const path of ["/cut", "/reset", "/half"]) {
  for (const reused of [false, true]) {
    for (const init of [{}, { method: "HEAD" }, { method: "DELETE" }, { method: "POST", body: "x" }, { method: "POST", body: stream(), duplex: "half" }] as any[]) {
      if (reused) await (await fetch(base + "/ok")).text();
      await new Promise((resolve) => setTimeout(resolve, 5));
      heads = [];
      let result: string;
      try {
        result = `status ${(await fetch(base + path, init)).status}`;
      } catch (error: any) {
        // A server that closes before it reads the body resets the connection.
        const lost = init.body && ["ECONNRESET", "UND_ERR_SOCKET"].includes(error.cause.code);
        result = `${error.name} ${error.message}, ${lost ? "lost" : `${error.cause.name} ${error.cause.code}`}`;
      }
      await new Promise((resolve) => setTimeout(resolve, 5));
      console.log(path, heads.join(), "->", result);
    }
  }
}
server.close();
