import { readFileSync } from "node:fs";
import http2 from "node:http2";
import https from "node:https";
import tls from "node:tls";

// What an SNICallback writes to its socket leaves with the end of the handshake,
// and the callback of the write comes after that, not with the handshake's own
// bytes: a socket destroyed there has sent everything.

const read = (name: string) => readFileSync(new URL(`../fixtures/${name}.pem`, import.meta.url));
const key = read("localhost-key");
const other = tls.createSecureContext({ key, cert: read("api-local-cert") });
const long = "x".repeat(100_000);
const log: string[] = [];
const options = {
  key, cert: read("localhost-cert"),
  SNICallback(this: any, name: string, answer: any) {
    this.write(name.startsWith("long") ? long : "early", () => {
      log.push("written");
      this.destroy();
    });
    if (name.endsWith("late.test")) setTimeout(() => answer(null, other), 20);
    else answer(null, other);
  },
};
const servers: [string, () => any][] = [
  ["tls", () => tls.createServer(options)],
  ["https", () => https.createServer(options)],
  ["http2", () => http2.createSecureServer({ ...options, allowHTTP1: true })],
];
for (const [label, create] of servers) {
  const server = create();
  server.on("tlsClientError", (error: any) => log.push(`tlsClientError ${error.code}`));
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  for (const version of ["TLSv1.2", "TLSv1.3"] as const) {
    for (const servername of ["now.test", "late.test", "long-now.test", "long-late.test"]) {
      let received = "";
      const client = tls.connect({
        host: "127.0.0.1", port: server.address().port, servername,
        rejectUnauthorized: false, ALPNProtocols: ["http/1.1"],
        minVersion: version, maxVersion: version,
      });
      client.on("data", (chunk) => (received += chunk));
      client.on("error", () => {});
      await new Promise((done) => client.on("close", done));
      const got = received === long ? "all of the long text" : received;
      console.log(label, version, servername, JSON.stringify(got), log.splice(0).join());
    }
  }
  server.close();
}
