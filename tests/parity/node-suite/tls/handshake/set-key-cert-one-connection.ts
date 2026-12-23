import * as tls from "node:tls";
import { readFileSync } from "node:fs";

// setKeyCert() on the socket of one client changes nothing for the others: they
// get the server's certificate, and the `ca` of a later setSecureContext()
// judges them.

const read = (name: string) =>
  readFileSync(new URL(`../fixtures/${name}.pem`, import.meta.url), "utf8");
const key = read("localhost-key");
const cert = read("localhost-cert");
const oldCa = read("cause-ca");
const pair = { key, cert: read("api-local-cert") };

const connect = (port: number, clientCert: string) =>
  new Promise<string>((done) => {
    let answer = "";
    let served = "";
    const client = tls.connect({
      host: "127.0.0.1", port, servername: "localhost", key, cert: clientCert, rejectUnauthorized: false,
    });
    client.on("secureConnect", () => (served = (client.getPeerCertificate() as any).subject?.CN));
    client.on("data", (chunk) => (answer += chunk));
    client.on("error", () => {});
    client.on("close", () => done(answer ? `${answer}, sees ${served}` : "refused"));
  });

const attempt = (socket: any, label: string, value: unknown) => {
  try {
    console.log(`  ${label}:`, socket.setKeyCert(value));
  } catch (error: any) {
    console.log(`  ${label}: ${error.name} ${error.code}`);
  }
};

for (const callsSetKeyCert of [false, true]) {
  let first = true;
  const server: any = tls.createServer({ key, cert, ca: oldCa, requestCert: true }, (socket: any) => {
    if (first && callsSetKeyCert) {
      attempt(socket, "undefined", undefined);
      attempt(socket, "null", null);
      attempt(socket, "number", 1);
      attempt(socket, "no pair", {});
      attempt(socket, "empty context", tls.createSecureContext({}));
      attempt(socket, "only a key", { key });
      attempt(socket, "only a certificate", { cert });
      console.log("  before:", socket.getCertificate().subject.CN);
      attempt(socket, "pair", pair);
      console.log("  after:", socket.getCertificate().subject.CN);
      attempt(socket, "context", tls.createSecureContext(pair));
    }
    first = false;
    socket.on("error", () => {});
    socket.end(`authorized ${socket.authorized}`);
  });
  server.on("tlsClientError", () => {});
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", () => done()));
  const port = server.address().port;
  console.log(`# setKeyCert ${callsSetKeyCert}`);
  console.log("old ca:", await connect(port, read("cause-leaf")));
  console.log("old ca again:", await connect(port, read("cause-leaf")));
  server.setSecureContext({ key, cert, ca: read("trust-ca") });
  console.log("replaced, old ca:", await connect(port, read("cause-leaf")));
  console.log("replaced, new ca:", await connect(port, read("trust-leaf-ca")));
  await new Promise<void>((done) => server.close(() => done()));
}
