import * as http2 from "node:http2";
import * as net from "node:net";
import * as tls from "node:tls";
import { readFileSync } from "node:fs";
import { ecdsa } from "../../tls/fixtures/ecdsa-pair.js";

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
let describe = (socket: any) =>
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
  const server = createServer("key" in options ? options : Object.assign(options, { key, cert }));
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

// An older protocol method narrows the versions.
await check("secureProtocol", { ca: cause, requestCert: true, secureProtocol: "TLSv1_2_method" }, ["right", "none"]);
await check("setSecureContext secureProtocol", { ca: cause, requestCert: true }, ["right"], (server) =>
  server.setSecureContext({ key, cert, ca: cause, secureProtocol: "SSLv23_method" }));
for (const options of [
  { secureProtocol: "TLSv1_2_method", minVersion: "TLSv1.2" },
  { secureProtocol: "nope", maxVersion: "TLSv1.3" },
  { secureProtocol: "TLSv1_3_method" },
  { secureProtocol: "SSLv3_method" },
]) {
  try {
    createServer({ key, cert, ...options });
    console.log("starts");
  } catch (error: any) {
    console.log(error.code, error.message);
  }
}

// The whole chain of a client, which ends in what the server trusts.
const issuers = describe;
describe = (socket) => {
  const levels = [`${socket.authorized} ${socket.authorizationError}`];
  const fields = (it: any) =>
    `${it.subject?.CN} < ${it.issuer?.CN} ${it.fingerprint256?.slice(0, 8)} ${Object.keys(it).join()}`;
  levels.push(fields(socket.getPeerCertificate()));
  let at = socket.getPeerCertificate(true);
  while (at) {
    levels.push(fields(at));
    if (at.issuerCertificate === at) levels.push("itself");
    at = at.issuerCertificate === at ? undefined : at.issuerCertificate;
  }
  return levels.join(" | ");
};
const lax = { requestCert: true, rejectUnauthorized: false };
clients["self-signed"] = cert;
await check("getPeerCertificate", { ca: cause, ...lax }, [...all, "self-signed"]);
await check("getPeerCertificate, no ca", lax, ["right", "chain", "self-signed"]);
await check("getPeerCertificate, setSecureContext", { ca: trust, ...lax }, ["right", "other ca"], (server) =>
  server.setSecureContext({ key, cert, ca: cause }));
describe = issuers;

// "*" stands for any characters but a dot, and the last name that matches wins.
const named = (...names: [string, string][]) => (server: any) =>
  names.forEach(([name, ca]) => server.addContext(name, { key, cert, ca }));
await check("addContext *", { ca: cause, requestCert: true },
  ["right @ localhost", "other ca @ localhost", "right @ a.test"], named(["*", trust]));
await check("addContext api*.Test", { ca: cause, requestCert: true },
  ["other ca @ api.test", "other ca @ API1.test", "right @ api1.test", "right @ api.x.test", "right @ xapi.test"],
  named(["api*.Test", trust]));
await check("addContext *.b.test", { ca: cause, requestCert: true },
  ["other ca @ a.b.test", "right @ a.a.b.test", "right @ b.test"], named(["*.b.test", trust]));
await check("addContext twice", { ca: cause, requestCert: true },
  ["right @ a.test", "other ca @ a.test", "right @ b.test"],
  named(["a.test", trust], ["a.test", cause], ["b.test", cause], ["*.test", trust], ["a.*", cause]));

// Reading an option runs the program, which may move what was read before.
const garbage = () => {
  const list = [];
  for (let i = 0; i < 50_000; i++) list.push({ text: "x" + i });
  return list.length > 0;
};
const getters: any = {
  get ca() { return garbage() && [trust, cause].map((pem) => Buffer.from(pem)); },
  get key() { return [{ get pem() { return garbage() && key; } }, { get pem() { return garbage() && ecdsa; } }]; },
  get cert() { return garbage() && [cert, ecdsa]; },
  get minVersion() { return garbage() && ["TLSv1", 2].join("."); },
  get maxVersion() { return garbage() && ["TLSv1", 3].join("."); },
};
const withGetters = (own: any) => Object.defineProperties(own, Object.getOwnPropertyDescriptors(getters));
await check("options with getters", withGetters({ requestCert: true }), ["right", "none"]);
await check("contexts with getters", { ca: trust, requestCert: true }, ["right", "right @ b.test"], (server) => {
  server.setSecureContext(withGetters({}));
  server.addContext("b.test", withGetters({}));
});

// A certificate of each key type: the client gets one that it can check.
async function served(title: string, options: any, versions = ["TLSv1.2", "TLSv1.3"]) {
  const server = createServer(options);
  server.on("tlsClientError", () => {});
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", () => done()));
  for (const version of versions) {
    const name = await new Promise((done) => {
      const client = tls.connect({
        host: "127.0.0.1", port: server.address().port, minVersion: version as any, maxVersion: version as any,
        rejectUnauthorized: false,
      }, () => {
        done(client.getPeerCertificate().subject.CN);
        client.destroy();
      });
      client.on("error", () => done("refused"));
    });
    console.log(`${title} ${version}: ${name}`);
  }
  await new Promise<void>((done) => server.close(() => done()));
}
// Not TLS 1.2, where the choice depends on the ciphers that the client lists.
await served("rsa, ecdsa", { key: [key, ecdsa], cert: [cert, ecdsa] }, ["TLSv1.3"]);
await served("ecdsa, rsa", { key: [ecdsa, key], cert: [cert, ecdsa] }, ["TLSv1.3"]);
await served("key without its certificate", { key: [ecdsa, key], cert: [cert] });
await served("key as pem", { key: [{ pem: key }], cert });
for (const [title, options] of Object.entries({
  "key of another type": { key: ecdsa, cert },
  "key of another certificate": { key: ecdsa, cert: [ecdsa, cause] },
})) {
  try {
    createServer(options);
    console.log(title, "starts");
  } catch (error: any) {
    console.log(title, error.code);
  }
}

// What the program hears when no version fits.
const modern = createServer({ key, cert, minVersion: "TLSv1.3" });
modern.on("tlsClientError", (error: any) => {
  console.log("tls 1.2 client:", error.code);
  modern.close();
});
modern.listen(0, "127.0.0.1", () =>
  tls.connect({ host: "127.0.0.1", port: modern.address().port, maxVersion: "TLSv1.2" })
    .on("error", () => {}));
await new Promise((done) => modern.on("close", done));

// A handshake that fails is an event, not the end of the process.
const server = createServer({ key, cert });
server.on("tlsClientError", (error: any) => console.log("tlsClientError", error instanceof Error));
server.listen(0, "127.0.0.1", () => {
  const client = net.connect(server.address().port, "127.0.0.1", () => client.write("not a handshake\r\n\r\n"));
  client.on("error", () => {});
  client.on("close", () => server.close(() => console.log("closed")));
  client.resume();
});
