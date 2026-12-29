import { spawn } from "node:child_process";
import { readFileSync } from "node:fs";
import http2 from "node:http2";
import https from "node:https";
import tls from "node:tls";

// SNICallback chooses the certificate for a client of another process, on every
// secure server, and what it refuses does not connect.

const names = ["now.test", "late.test", "none.test", "error.test", "throw.test", "wrong.test", ""];
const port = Number(process.env.SNI_PORT);
if (port) {
  for (const servername of names) {
    for (const version of ["TLSv1.2", "TLSv1.3"] as const) {
      const result = await new Promise<string>((done) => {
        let served = "refused";
        const client = tls.connect({
          host: "127.0.0.1", port, servername, rejectUnauthorized: false,
          minVersion: version, maxVersion: version, ALPNProtocols: ["http/1.1"],
        });
        client.on("secureConnect", () => {
          served = String((client.getPeerCertificate() as any).subject?.CN);
          client.end("GET / HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n");
        });
        client.on("data", () => {});
        client.on("error", () => {});
        client.on("close", () => done(served));
      });
      console.log(`client ${servername || "no name"} ${version}: ${result}`);
    }
  }
} else {
  const read = (name: string) => readFileSync(new URL(`../fixtures/${name}.pem`, import.meta.url));
  const key = read("localhost-key");
  const other = tls.createSecureContext({ key, cert: read("api-local-cert") });
  const options = (log: string[]) => ({
    key,
    cert: read("localhost-cert"),
    SNICallback(this: any, name: string, answer: any) {
      log.push(`asked ${name} ${this instanceof tls.TLSSocket}`);
      if (name === "now.test") answer(null, other);
      else if (name === "late.test") setTimeout(() => answer(null, other), 5);
      else if (name === "none.test") answer(null);
      else if (name === "error.test") answer(new Error("not this one"));
      else if (name === "wrong.test") answer(null, { key });
      else throw new Error("thrown");
    },
  });
  const servers: [string, (log: string[]) => any][] = [
    ["tls", (log) => tls.createServer(options(log), (socket) => {
      socket.on("error", () => {});
      socket.end("done");
    })],
    ["https", (log) => https.createServer(options(log), (_, response) => response.end("done"))],
    ["http2", (log) => http2.createSecureServer({ ...options(log), allowHTTP1: true }, (_, response) => response.end("done"))],
  ];
  for (const [label, create] of servers) {
    const log: string[] = [];
    const server = create(log);
    server.on("tlsClientError", (error: any, socket: any) => {
      log.push(`tlsClientError ${error.code} ${error.message} ${socket.servername}`);
    });
    await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
    console.log(`# ${label}`);
    const child = spawn(process.execPath, [...process.execArgv, ...process.argv.slice(1)], {
      env: { ...process.env, SNI_PORT: String(server.address().port) },
      stdio: ["ignore", "pipe", "inherit"],
    });
    let printed = "";
    child.stdout.on("data", (chunk) => (printed += chunk));
    await new Promise((done) => child.on("close", done));
    console.log(printed + log.join("\n"));
    server.close();
  }
}
