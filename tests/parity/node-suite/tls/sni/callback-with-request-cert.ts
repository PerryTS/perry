import { readFileSync } from "node:fs";
import http2 from "node:http2";
import https from "node:https";
import tls from "node:tls";

// The context that SNICallback chose judges the certificate of the client.

const read = (name: string) => readFileSync(new URL(`../fixtures/${name}.pem`, import.meta.url));
const key = read("localhost-key");
const cert = read("localhost-cert");
const contexts: Record<string, any> = {
  "trust.test": tls.createSecureContext({ key, cert, ca: read("trust-ca") }),
  "cause.test": tls.createSecureContext({ key, cert, ca: read("cause-ca") }),
  "roots.test": tls.createSecureContext({ key, cert }),
  "empty.test": tls.createSecureContext({ ca: read("trust-ca") }),
};
const SNICallback = (name: string, answer: any) => answer(null, contexts[name]);
const servers: [string, (options: any) => any][] = [
  ["tls", (options) => tls.createServer(options)],
  ["https", (options) => https.createServer(options)],
  ["http2", (options) => http2.createSecureServer({ ...options, allowHTTP1: true })],
];
const clients: [string, any][] = [
  ["trust-leaf-cn-only", { key, cert: read("trust-leaf-cn-only") }],
  ["cause-leaf", { key, cert: read("cause-leaf") }],
  ["no certificate", {}],
];
for (const [label, create] of servers) {
  const server = create({ key, cert, ca: read("cause-ca"), requestCert: true, SNICallback });
  let judged: (verdict: string) => void;
  server.on("tlsClientError", (error: any, socket: any) => judged(`refused ${error.code} ${socket.authorizationError}`));
  server.on(label === "http2" ? "session" : "secureConnection", (it: any) => judged(`authorized ${(label === "http2" ? it.socket : it).authorized}`));
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  for (const servername of [...Object.keys(contexts), "other.test"]) {
    for (const [name, given] of clients) {
      const verdict = await new Promise<string>((done) => {
        const client = tls.connect({
          ...given, host: "127.0.0.1", port: server.address().port, servername,
          rejectUnauthorized: false, ALPNProtocols: label === "http2" ? ["h2"] : [],
        });
        client.on("error", () => {});
        judged = (it) => {
          client.destroy();
          done(it);
        };
      });
      console.log(label, servername, name, verdict);
    }
  }
  await new Promise<void>((done) => server.close(() => done()));
}
