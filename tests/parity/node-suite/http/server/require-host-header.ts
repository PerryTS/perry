import { createServer, type Server } from "node:http";
import { connect, type AddressInfo } from "node:net";

// An HTTP/1.1 request without `Host` is refused by the server's
// `requireHostHeader` as it stands then; an empty `Host` is one.
function listen(options: object): Promise<Server> {
  const server = createServer(options, (req, res) => {
    let body = "";
    req.on("data", (chunk) => { body += chunk; });
    req.on("end", () => {
      console.log("  request", req.url, typeof req.headers.host, JSON.stringify(req.rawHeaders), JSON.stringify(body));
      res.end("ok");
    });
  });
  return new Promise((resolve) => server.listen(0, "127.0.0.1", () => resolve(server)));
}

function send(server: Server, text: string): Promise<void> {
  return new Promise((resolve, reject) => {
    let answer = "";
    const socket = connect((server.address() as AddressInfo).port, "127.0.0.1", () => socket.write(text));
    socket.setEncoding("latin1");
    socket.on("data", (chunk) => {
      answer += chunk;
      if (answer.endsWith("ok")) socket.end();
    });
    socket.on("error", reject);
    socket.on("close", () => {
      const [head, body] = answer.split("\r\n\r\n", 2);
      const lines = head.split("\r\n").map((line) => line.replace(/^(date): .*/i, "$1"));
      console.log("  " + lines.sort().join(" | "), JSON.stringify(body));
      resolve();
    });
  });
}

const without = "GET /without HTTP/1.1\r\nX-A: b\r\n\r\n";
const empty = "GET /empty HTTP/1.1\r\nX-A: b\r\nHost:\r\n\r\n";
const blank = "GET /blank HTTP/1.1\r\nhost:  \r\nX-A: b\r\n\r\n";
const post = "POST /post HTTP/1.1\r\nContent-Length: 2\r\n\r\nhi";
const old = "GET /old HTTP/1.0\r\n\r\n";

for (const options of [{}, { requireHostHeader: true }, { requireHostHeader: false }]) {
  console.log(JSON.stringify(options));
  const server = await listen(options);
  for (const text of [without, empty, blank, post, old]) await send(server, text);
  server.close();
}
const server: any = await listen({});
server.requireHostHeader = false;
console.log("assigned false");
await send(server, without);
server.requireHostHeader = true;
console.log("assigned true");
await send(server, without);
server.close();
// The blanks of an empty `Host` do not count as its size: 5 bytes here.
for (const maxHeaderSize of [5, 6]) {
  const small = await listen({ maxHeaderSize });
  small.on("clientError", (error: any, socket) => { console.log("  refused", error.code); socket.destroy(); });
  for (const host of ["Host:", "Host: ", "Host: \t "]) await send(small, `GET / HTTP/1.1\r\n${host}\r\n\r\n`);
  small.close();
}
