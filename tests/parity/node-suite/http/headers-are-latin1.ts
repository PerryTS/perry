// A byte of a field is one character, whatever the bytes spell in UTF-8.
import * as http from "node:http";
import * as net from "node:net";
import { once } from "node:events";

const hex = (value: any) => (value === undefined ? value : Buffer.from(String(value), "utf16le").toString("hex"));
const utf8 = Buffer.from("é✓", "utf8").toString("latin1");
const server = http.createServer(async (req, res) => {
  console.log("request", hex(req.headers["x-b"]), hex(req.headers["x-u"]));
  console.log("raw", hex(req.rawHeaders[req.rawHeaders.findIndex((name) => name.toLowerCase() === "x-b") + 1]));
  req.resume();
  await once(req, "end");
  console.log("request trailers", hex(req.trailers["x-t"]), hex(req.trailers["x-b"]));
  res.writeHead(200, { "x-b": "caf\xe9", "x-u": utf8, trailer: "x-t" });
  res.write("x");
  res.addTrailers({ "x-t": utf8 });
  res.end();
});
await once(server.listen(0, "127.0.0.1"), "listening");
const port = (server.address() as any).port;

const raw = net.connect(port, "127.0.0.1");
raw.write(Buffer.from(
  `POST / HTTP/1.1\r\nx-b: caf\xe9\r\nx-u: ${utf8}\r\nHost: a\r\nConnection: close\r\nTransfer-Encoding: chunked\r\n\r\n0\r\nx-t: ${utf8}\r\nx-b: \xff\r\n\r\n`,
  "latin1",
));
let wire = "";
raw.on("data", (data) => { wire += data.toString("latin1"); });
await once(raw, "close");
console.log("sent", hex(/x-b: (.*)\r/.exec(wire)![1]), hex(/x-u: (.*)\r/.exec(wire)![1]), hex(/x-t: (.*)\r/.exec(wire)![1]));

const request = http.request({ port, host: "127.0.0.1", method: "POST", headers: { "x-b": "caf\xe9", "x-u": utf8 } });
request.end();
const [response] = await once(request, "response");
console.log("response", hex(response.headers["x-b"]), hex(response.headers["x-u"]));
response.resume();
await once(response, "end");
console.log("response trailers", hex(response.trailers["x-t"]));

const fetched = await fetch(`http://127.0.0.1:${port}/`, { headers: { "x-b": "caf\xe9", "x-u": utf8 } });
console.log("fetch", hex(fetched.headers.get("x-b")), hex(fetched.headers.get("x-u")));
await fetched.text();
server.close();
server.closeAllConnections();

const reason = net.createServer((socket) => socket.end(Buffer.from("HTTP/1.1 200 Caf\xe9\r\nx-b: \xff\r\nContent-Length: 0\r\n\r\n", "latin1")));
await once(reason.listen(0, "127.0.0.1"), "listening");
const [odd] = await once(http.get({ port: (reason.address() as any).port, host: "127.0.0.1", agent: false }), "response");
console.log("reason", hex(odd.statusMessage), hex(odd.headers["x-b"]));
odd.resume();
reason.close();
