import { readFileSync } from "node:fs";
import http2 from "node:http2";
import https from "node:https";
import tls from "node:tls";

// SNICallback can answer with the `context` of a SecureContext, and with any
// object that has one. Another object refuses the client, and any other value
// chooses none.

const read = (name: string) => readFileSync(new URL(`../fixtures/${name}.pem`, import.meta.url));
const key = read("localhost-key");
const other: any = tls.createSecureContext({ key, cert: read("api-local-cert") });
const own: any = tls.createSecureContext({ key, cert: read("localhost-cert") });
const answers: Record<string, any> = {
  "context.test": other,
  "native.test": other.context,
  "again.test": other.context,
  "holder.test": { context: other.context },
  "changed.test": Object.create(other, { context: { value: own.context } }),
  "own.test": own,
  "empty.test": {},
  "empty-holder.test": { context: {} },
  "forged.test": Object.defineProperty({}, "contextId", { value: other.context.contextId ?? 1 }),
  "options.test": { key, cert: read("api-local-cert") },
  "falsy.test": 0,
  "text.test": "context",
  "symbol.test": Symbol("context"),
};
const options = {
  key, cert: read("localhost-cert"),
  SNICallback: (name: string, answer: any) => answer(null, answers[name]),
};
const servers: [string, () => any][] = [
  ["tls", () => tls.createServer(options)],
  ["https", () => https.createServer(options)],
  ["http2", () => http2.createSecureServer({ ...options, allowHTTP1: true })],
];
for (const [label, create] of servers) {
  const server = create();
  const log: string[] = [];
  server.on("tlsClientError", (error: any) => {
    // The client hangs up as soon as it is served.
    if (error.code !== "ECONNRESET") log.push(`${error.code} ${error.message}`);
  });
  server.on("secureConnection", (socket: any) => socket.on("error", () => {}));
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  for (const servername of Object.keys(answers)) {
    const served = await new Promise<string>((done) => {
      let subject = "refused";
      const client = tls.connect({
        host: "127.0.0.1", port: server.address().port, servername,
        rejectUnauthorized: false, ALPNProtocols: ["http/1.1"],
      });
      client.on("secureConnect", () => {
        subject = String((client.getPeerCertificate() as any).subject?.CN);
        client.destroy();
      });
      client.on("error", () => {});
      client.on("close", () => done(subject));
    });
    await new Promise((done) => setTimeout(done, 10));
    console.log(label, servername, served, log.splice(0).join());
  }
  server.close();
}
