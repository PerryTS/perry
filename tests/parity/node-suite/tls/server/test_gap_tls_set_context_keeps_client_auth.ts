import tls from "node:tls";
import { readFileSync } from "node:fs";

const fixtures = new URL("../fixtures/", import.meta.url);
const key = readFileSync(new URL("localhost-key.pem", fixtures));
const cert = readFileSync(new URL("localhost-cert.pem", fixtures));
const server: any = tls.createServer({ key, cert, ca: cert, requestCert: true, rejectUnauthorized: false }, socket => {
  console.log("client", (socket as any).getPeerCertificate().subject?.CN);
  socket.end();
});
server.listen(0, "127.0.0.1", () => {
  connect(() => {
    server.setSecureContext({ key, cert, ca: cert });
    connect(() => server.close());
  });
});
function connect(done: () => void) {
  const client = tls.connect({
    host: "127.0.0.1", port: server.address().port, key, cert, rejectUnauthorized: false,
  });
  client.on("close", done);
  client.resume();
}
