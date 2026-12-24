// `allowHTTP1` serves HTTP/1.1 in a program that does not import node:http.
import * as http2 from "node:http2";
import { readFileSync } from "node:fs";
import * as tls from "node:tls";

const fixture = "tests/parity/node-suite/tls/fixtures/localhost-";
const options = { key: readFileSync(fixture + "key.pem"), cert: readFileSync(fixture + "cert.pem"), allowHTTP1: true };
const server = http2.createSecureServer(options, (req, res) => {
  let body = "";
  req.on("data", (chunk) => { body += chunk; });
  req.on("end", () => res.end(`${req.httpVersion} ${req.headers.host} ${body}`));
});
server.listen(0, "127.0.0.1", () => {
  const { port } = server.address() as any;
  const socket = tls.connect({ port, host: "127.0.0.1", rejectUnauthorized: false, ALPNProtocols: ["http/1.1"] }, () => {
    socket.write("POST / HTTP/1.1\r\nHost: a\r\nContent-Length: 2\r\nConnection: close\r\n\r\nhi");
  });
  let text = "";
  socket.on("data", (chunk) => { text += chunk; });
  socket.on("end", () => {
    console.log(text.split("\r\n")[0], text.split("\r\n\r\n")[1].includes("1.1 a hi"));
    server.close();
  });
});
