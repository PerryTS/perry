import * as http2 from "node:http2";
import * as net from "node:net";
import * as tls from "node:tls";
import { readFileSync } from "node:fs";

// Whom an http2 server lets in, and what it tells the program about them.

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
const createServer = (options: any): any => {
  const server = http2.createSecureServer(options, (request, response) =>
    response.end(describe(request.socket)));
  const note = (event: string, session: any) =>
    report.push(`${event} ${session.socket.authorized}`);
  server.on("session", (session) => note("session", session));
  server.on("stream", (stream) => note("stream", stream.session));
  return server;
};

// One request on a raw socket: the preface, SETTINGS and a HEADERS frame that
// ends the stream (GET, https, "/", localhost).
const wire = Buffer.concat([
  Buffer.from("PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n"),
  Buffer.from([0, 0, 0, 4, 0, 0, 0, 0, 0]),
  Buffer.from([0, 0, 14, 1, 5, 0, 0, 0, 1, 0x82, 0x87, 0x84, 0x41, 9]),
  Buffer.from("localhost"),
]);

const get = (port: number, options: any) =>
  new Promise<string>((done) => {
    const client = tls.connect(
      { host: "127.0.0.1", port, ALPNProtocols: ["h2"], ...options }, () => client.write(wire));
    let input = Buffer.alloc(0);
    let body = "";
    client.on("data", (chunk) => {
      input = Buffer.concat([input, chunk]);
      while (input.length >= 9 && input.length >= 9 + input.readUIntBE(0, 3)) {
        const end = 9 + input.readUIntBE(0, 3);
        if (input[3] === 0) body += input.toString("utf8", 9, end);
        if (input[3] === 0 && input[4] & 1) client.end();
        input = input.subarray(end);
      }
    });
    client.on("error", () => {});
    const settle = () => setTimeout(done, 20, body || "refused");
    client.on("end", settle);
    client.on("close", settle);
  });

async function check(title: string, options: any, names = all, setup?: (server: any) => void) {
  console.log(`# ${title}`);
  const server = createServer(Object.assign(options, { key, cert }));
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

// Reading an option runs the program, which may move the request listener.
await check("option with a getter", {
  requestCert: true,
  get ca() {
    const garbage = [];
    for (let i = 0; i < 200_000; i++) garbage.push({ text: "x" + i });
    return garbage.length ? cause : trust;
  },
}, ["right"]);

// A handshake that fails is an event, not the end of the process.
const server = createServer({ key, cert });
server.on("tlsClientError", (error: any) => console.log("tlsClientError", error instanceof Error));
server.listen(0, "127.0.0.1", () => {
  const client = net.connect(server.address().port, "127.0.0.1", () => client.write("not a handshake\r\n\r\n"));
  client.on("error", () => {});
  client.on("close", () => server.close(() => console.log("closed")));
  client.resume();
});
