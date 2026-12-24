import tls from "node:tls";
import https from "node:https";
import { readFileSync } from "node:fs";

const fixtures = new URL("../fixtures/", import.meta.url);
const key = readFileSync(new URL("localhost-key.pem", fixtures));
const cert = readFileSync(new URL("localhost-cert.pem", fixtures));
const replacement = readFileSync(new URL("api-local-cert.pem", fixtures));
const server = https.createServer({ key, cert });
server.on("secureConnection", socket => socket.end());
server.listen(0, "127.0.0.1", () => {
  server.setSecureContext({ key, cert: replacement });
  server.addContext("*.example", tls.createSecureContext({ key, cert }));
  connect("fallback.local", () => connect("api.example", () => server.close()));
});
function connect(servername: string, done: () => void) {
  const client = tls.connect({
    host: "127.0.0.1", port: (server.address() as any).port,
    servername, rejectUnauthorized: false,
  });
  client.on("secureConnect", () => console.log(servername, client.getPeerCertificate().subject.CN));
  client.on("close", done);
}
