import { createServer, ServerResponse } from "node:http";
import { connect, type AddressInfo } from "node:net";

// `res.shouldKeepAlive` starts as the request asks and decides the connection
// the head announces. An HTTP/1.0 body without a length ends with it.
let answer: (res: ServerResponse) => void = () => {};
class Closing extends ServerResponse {
  constructor(...args: any[]) { super(...(args as [any])); this.shouldKeepAlive = false; }
}
class Keeping extends ServerResponse {
  constructor(...args: any[]) { super(...(args as [any])); this.shouldKeepAlive = true; }
}
const servers = [{}, { ServerResponse: Closing }, { ServerResponse: Keeping }].map((options) =>
  createServer(options as any, (_req, res) => answer(res)));
for (const server of servers) await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
const ports = servers.map((server) => (server.address() as AddressInfo).port);
let port = ports[0];

/** The answer to `head`, and to a second request if the connection is kept. */
function exchange(head: string): Promise<string> {
  return new Promise((resolve, reject) => {
    let text = "";
    let asked = false;
    const socket = connect(port, "127.0.0.1", () => socket.write(head));
    socket.setEncoding("latin1");
    socket.on("data", (chunk) => {
      text += chunk;
      if (!asked && text.includes("!")) {
        asked = true;
        answer = (res) => { res.setHeader("Connection", "close"); res.end("again"); };
        socket.write("GET / HTTP/1.1\r\nHost: a\r\n\r\n");
      }
    });
    socket.on("error", (error: any) => { if (error.code !== "EPIPE" && error.code !== "ECONNRESET") reject(error); });
    socket.on("close", () => resolve(text));
  });
}

const request = (version: string, connection?: string, method = "GET") =>
  `${method} / HTTP/${version}\r\nHost: a\r\n${connection ? `Connection: ${connection}\r\n` : ""}\r\n`;

async function show(name: string, head: string, handler: (res: ServerResponse) => void) {
  answer = (res) => {
    console.log(name, "starts", res.shouldKeepAlive);
    handler(res);
  };
  const text = await exchange(head);
  const heads = text.split("HTTP/1.1 ").slice(1).map((part) => {
    const [top, body] = part.split(/\r\n\r\n/, 2);
    const lines = top.split("\r\n").filter((line) => /^(connection|keep-alive|content-length|transfer-encoding):/i.test(line));
    return [...lines.sort(), JSON.stringify(body)].join(" | ");
  });
  for (const line of heads) console.log("  " + line);
}

await show("1.1", request("1.1"), (res) => res.end("!"));
await show("1.1 end", request("1.1"), (res) => { res.shouldKeepAlive = false; res.end("!"); });
await show("1.1 write", request("1.1"), (res) => { res.shouldKeepAlive = false; res.write("a"); res.end("!"); });
await show("1.1 writeHead", request("1.1"), (res) => {
  res.shouldKeepAlive = false;
  res.writeHead(200, { "Content-Length": 1 });
  res.end("!");
});
await show("1.1 after the head", request("1.1"), (res) => {
  res.writeHead(200, { "Content-Length": 1 });
  res.shouldKeepAlive = false;
  res.end("!");
});
await show("1.1 named", request("1.1"), (res) => {
  res.shouldKeepAlive = false;
  res.setHeader("Connection", "keep-alive");
  res.end("!");
});
await show("1.1 falsy", request("1.1"), (res) => { (res as any).shouldKeepAlive = 0; res.end("!"); });
await show("1.1 close", request("1.1", "close"), (res) => res.end("!"));
await show("1.1 list", request("1.1", "x, Close"), (res) => res.end("!"));
await show("1.0", request("1.0"), (res) => res.end("!"));
await show("1.0 kept", request("1.0", "keep-alive"), (res) => {
  res.setHeader("Content-Length", 1);
  res.end("!");
});
await show("1.0 no length", request("1.0", "keep-alive"), (res) => res.end("!"));
await show("1.0 written", request("1.0", "keep-alive"), (res) => { res.write("a"); res.end("!"); });
await show("1.0 writeHead", request("1.0", "keep-alive"), (res) => { res.writeHead(200, { a: "b" }); res.end("!"); });
await show("1.0 named", request("1.0", "keep-alive"), (res) => { res.setHeader("Connection", "keep-alive"); res.end("!"); });
await show("1.0 named, written", request("1.0"), (res) => {
  res.writeHead(200, { Connection: "keep-alive" });
  res.write("a");
  res.end("!");
});
await show("1.0 refused", request("1.0", "keep-alive"), (res) => {
  res.shouldKeepAlive = false;
  res.setHeader("Content-Length", 1);
  res.end("!");
});
await show("1.0 HEAD", request("1.0", "keep-alive", "HEAD"), (res) => res.end("!"));

const sized = (res: ServerResponse) => { res.setHeader("Content-Length", 1); res.end("!"); };
for (const own of [1, 2]) {
  // The server's assignment comes after the constructor of its class.
  port = ports[own];
  await show(`class ${own}, 1.1`, request("1.1"), (res) => res.end("!"));
  await show(`class ${own}, 1.1 close`, request("1.1", "close"), sized);
  await show(`class ${own}, 1.0`, request("1.0"), sized);
  await show(`class ${own}, 1.0 kept`, request("1.0", "keep-alive"), sized);
}
for (const server of servers) server.close();
