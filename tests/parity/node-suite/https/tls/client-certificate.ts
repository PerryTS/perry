import * as https from "node:https";
import * as tls from "node:tls";
import { readFileSync } from "node:fs";

// Whom an https server lets in, and what it tells the program about them.

const fixture = (name: string) =>
  readFileSync(new URL(`../../tls/fixtures/${name}.pem`, import.meta.url), "utf8");
const key = fixture("localhost-key");
const cert = fixture("localhost-cert");
const cause = fixture("cause-ca");
const trust = fixture("trust-ca");

// What a client presents. All these certificates share one key.
const clients: Record<string, string | undefined> = {
  none: undefined,
  right: fixture("cause-leaf"),
  chain: fixture("cause-leaf-by-intermediate") + fixture("cause-intermediate"),
  "no intermediate": fixture("cause-leaf-by-intermediate"),
  expired: fixture("cause-leaf-expired"),
  "other ca": fixture("trust-leaf-ca"),
};
const all = Object.keys(clients);

let report: string[] = [];
const describe = (socket: any) =>
  `${socket.authorized} ${socket.authorizationError} ${socket.getPeerCertificate()?.issuer?.CN}`;
const createServer = (options: any): any =>
  https.createServer(options, (request, response) => response.end(describe(request.socket)));

const get = (port: number, options: any) =>
  new Promise<string>((done) => {
    const client = tls.connect({ host: "127.0.0.1", port, ...options }, () =>
      client.write("GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"));
    let answer = "";
    client.on("data", (chunk) => (answer += chunk));
    client.on("error", () => {});
    const settle = () =>
      setTimeout(done, 20, answer.split("\r\n").find((line) => /^(true|false) /.test(line)) ?? "refused");
    client.on("end", settle);
    client.on("close", settle);
  });

async function check(title: string, options: any, names = all, setup?: (server: any) => void) {
  console.log(`# ${title}`);
  const server = createServer({ key, cert, ...options });
  setup?.(server);
  // The same socket reports its verdict to the listener.
  server.on("tlsClientError", (error: any, socket: any) =>
    report.push(`${error.code} ${socket.authorized} ${socket.authorizationError}`));
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", () => done()));
  for (const version of ["TLSv1.2", "TLSv1.3"] as const) {
    for (const name of names) {
      const [client, servername = "localhost"] = name.split(" @ ");
      report = [];
      const answer = await get(server.address().port, {
        servername,
        key: clients[client] && key,
        cert: clients[client],
        minVersion: version,
        maxVersion: version,
        rejectUnauthorized: false,
      });
      console.log(`${version} ${name}: ${answer} [${report.join("; ")}]`);
    }
  }
  await new Promise<void>((done) => server.close(() => done()));
}

await check("requestCert", { ca: cause, requestCert: true });
await check("requestCert, rejectUnauthorized", { ca: cause, requestCert: true, rejectUnauthorized: true });
await check("requestCert, not rejectUnauthorized", { ca: cause, requestCert: true, rejectUnauthorized: false });
await check("rejectUnauthorized alone", { ca: cause, rejectUnauthorized: true }, ["none", "right"]);
await check("no option", { ca: cause }, ["none", "right"]);
await check("no ca", { requestCert: true }, ["right"]);
await check("list of ca", { ca: [trust, cause], requestCert: true }, ["right", "other ca"]);
await check("bundle of ca", { ca: trust + cause, requestCert: true }, ["right", "other ca"]);
await check("setSecureContext", { ca: cause, requestCert: true }, ["right", "other ca"], (server) =>
  server.setSecureContext({ key, cert, ca: trust }));
await check("addContext", { ca: cause, requestCert: true },
  ["right", "other ca", "right @ b.test", "other ca @ b.test"], (server) =>
  server.addContext("b.test", { key, cert, ca: trust }));
