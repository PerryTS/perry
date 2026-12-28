import http from "node:http";
import net from "node:net";

// A response whose Content-Length and Transfer-Encoding were removed is
// framed by the end of the connection.
const forms: [string, (r: http.ServerResponse) => void][] = [
  ["length", (r) => { r.removeHeader("Content-Length"); r.end("abc"); }],
  ["encoding, pieces", (r) => { r.removeHeader("Transfer-Encoding"); r.write("a"); r.end("bc"); }],
  ["both", (r) => { r.removeHeader("Content-Length"); r.removeHeader("Transfer-Encoding"); r.end("abc"); }],
  ["both, pieces", (r) => {
    r.removeHeader("content-length");
    r.removeHeader("transfer-encoding");
    r.write("a");
    r.end("bc");
  }],
  ["connection", (r) => { r.removeHeader("Connection"); r.end("abc"); }],
];
for (const [label, answer] of forms) {
  const server = http.createServer((_, response) => {
    response.removeHeader("Date");
    answer(response);
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", () => done()));
  const client = net.connect((server.address() as net.AddressInfo).port, "127.0.0.1");
  let got = "";
  let closed = false;
  client.on("data", (chunk) => (got += chunk));
  client.on("close", () => (closed = true));
  client.write("GET / HTTP/1.1\r\nHost: a\r\n\r\n");
  await new Promise((done) => setTimeout(done, 100));
  console.log(label, closed, JSON.stringify(got));
  client.destroy();
  server.close();
}
