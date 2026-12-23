import * as tls from "node:tls";
import { readFileSync } from "node:fs";
import { ecdsa } from "./ecdsa-pair.js";

// Which certificate a server shows, whose `ca` judges the client and which
// `requestCert` counts, for each way to give it a context.

const read = (name) => readFileSync(new URL(`./${name}.pem`, import.meta.url), "utf8");
const key = read("localhost-key");
const cert = read("localhost-cert");
// The server is "localhost" and trusts one CA. A context is "ecdsa" and trusts another.
const own = { key, cert, ca: read("cause-ca"), requestCert: true };
const pair = { key: ecdsa, cert: ecdsa };
const other = { ...pair, ca: read("trust-ca") };
const clients = {
  "server's": { key, cert: read("cause-leaf") },
  "context's": { key, cert: read("trust-leaf-ca") },
  none: {},
};
const lax = { requestCert: false, rejectUnauthorized: false };

const connect = (port, options) =>
  new Promise((done) => {
    let served = "nobody";
    let answer = "";
    let session;
    const client = tls.connect({
      host: "127.0.0.1", port, rejectUnauthorized: false, ALPNProtocols: ["http/1.1"], ...options,
    }, () => {
      served = client.getPeerCertificate().subject?.CN;
      client.write("GET / HTTP/1.1\r\nHost: b.test\r\nConnection: close\r\n\r\n");
    });
    client.on("session", (it) => (session = it));
    client.on("data", (chunk) => (answer += chunk));
    client.on("error", () => {});
    const finish = () => {
      const verdict = answer.split("\r\n").find((line) => /^(true|false) /.test(line));
      done({ session, text: `${served} ${verdict ?? "refused"}` });
      client.destroy();
    };
    client.on("end", finish);
    client.on("close", finish);
  });

const listen = (server) =>
  new Promise((done) => server.listen(0, "127.0.0.1", () => done(server.address().port)));

export async function serverContexts(make) {
  const createServer = (options) => {
    const server = make(options, (request, response) =>
      response.end(`${request.socket.authorized} ${request.socket.authorizationError}\r\n`));
    server.on("tlsClientError", () => {});
    return server;
  };

  async function check(title, options, setup, servername = "b.test") {
    const server = createServer(options);
    setup?.(server);
    const port = await listen(server);
    for (const [name, client] of Object.entries(clients)) {
      const seen = {};
      for (const version of ["TLSv1.2", "TLSv1.3"]) {
        const { text } = await connect(port, { ...client, servername, minVersion: version, maxVersion: version });
        seen[version] = text;
      }
      const same = seen["TLSv1.2"] === seen["TLSv1.3"];
      console.log(`${title}; client: ${name}; ${same ? seen["TLSv1.2"] : JSON.stringify(seen)}`);
    }
    await new Promise((done) => server.close(done));
  }
  const add = (context, name = "b.test") => (server) => server.addContext(name, context);
  const set = (context) => (server) => server.setSecureContext(context);
  const from = tls.createSecureContext;

  await check("options", own);
  await check("options, not rejectUnauthorized", { ...own, rejectUnauthorized: false });
  await check("options, rejectUnauthorized 0", { ...own, rejectUnauthorized: 0 });
  await check("options, no requestCert", { ...own, requestCert: undefined });
  await check("options, requestCert 1", { ...own, requestCert: 1 });
  await check("options, all inherited", Object.create(own));
  await check("options, inherited requestCert", Object.assign(Object.create({ requestCert: true }), { key, cert }));
  await check("options, inherited rejectUnauthorized",
    Object.assign(Object.create({ rejectUnauthorized: false }), own));
  await check("options, inherited ca",
    Object.assign(Object.create({ ca: own.ca }), { key, cert, requestCert: true }));
  await check("options, a SecureContext", from(own));

  await check("setSecureContext", own, set(other));
  await check("setSecureContext, SecureContext", own, set(from(other)));
  await check("setSecureContext, inherits a SecureContext", own, set(Object.create(from(other))));
  await check("setSecureContext, copy of a SecureContext", own, set({ ...from(other) }));
  await check("setSecureContext, inherited", own, set(Object.create(other)));
  await check("setSecureContext, only ca", own, set({ ca: other.ca }));
  await check("setSecureContext, only key and cert", own, set(pair));
  await check("setSecureContext, lax", own, set({ ...other, ...lax }));
  await check("setSecureContext, strict", { ...own, ...lax }, set({ ...other, requestCert: true }));

  await check("addContext", own, add(other));
  await check("addContext, SecureContext", own, add(from(other)));
  await check("addContext, inherits a SecureContext", own, add(Object.create(from(other))));
  await check("addContext, copy of a SecureContext", own, add({ ...from(other) }));
  await check("addContext, inherited", own, add(Object.create(other)));
  await check("addContext, only ca", own, add({ ca: other.ca }));
  await check("addContext, SecureContext, only ca", own, add(from({ ca: other.ca })));
  await check("addContext, only key and cert", own, add(pair));
  await check("addContext, only cert and ca", own, add({ cert: ecdsa, ca: other.ca }));
  await check("addContext, only key and ca", own, add({ key: ecdsa, ca: other.ca }));
  await check("addContext, last key is ecdsa", own, add({ key: [key, ecdsa], cert: [ecdsa, cert], ca: other.ca }));
  await check("addContext, last key is rsa", own, add({ key: [ecdsa, key], cert: [cert, ecdsa], ca: other.ca }));
  await check("addContext, last key without cert", own, add({ key: [ecdsa, key], cert: [ecdsa], ca: other.ca }));
  await check("addContext, last cert without key", own, add({ key: [ecdsa], cert: [ecdsa, cert], ca: other.ca }));
  await check("addContext, lax", own, add({ ...other, ...lax }));
  await check("addContext, strict", { ...own, ...lax }, add({ ...other, requestCert: true }));
  await check("addContext, to a server that lets in", { ...own, rejectUnauthorized: false }, add(other));
  await check("addContext, asked for another name", own, add(other), "c.test");
  await check("addContext, asked for no name", own, add(other), "");
  await check("addContext, then only ca", own, (server) => {
    add(other)(server);
    add({ ca: other.ca })(server);
  });
  await check("addContext, then setSecureContext", own, (server) => {
    add({ ca: other.ca })(server);
    set({ ...pair, ca: own.ca })(server);
  });

  // A client that comes back with its session.
  for (const version of ["TLSv1.2", "TLSv1.3"]) {
    for (const [title, name, setup] of [
      ["server", "server's", undefined],
      ["context", "context's", add(other)],
      ["only ca", "server's", add({ ca: other.ca })],
    ]) {
      const server = createServer(own);
      setup?.(server);
      const port = await listen(server);
      const options = { ...clients[name], servername: "b.test", minVersion: version, maxVersion: version };
      const verdict = ({ text }) => text.replace(/^\S+ /, "");
      const first = await connect(port, options);
      const again = await connect(port, { ...options, session: first.session });
      set({ key, cert, ca: read("api-local-cert") })(server);
      const after = await connect(port, { ...options, session: first.session });
      console.log(`session, ${title} ${version}: ${[first, again, after].map(verdict).join("; ")}`);
      await new Promise((done) => server.close(done));
    }
  }

  // Each option is read once, so what was checked is what is used.
  const reads = {};
  const counted = {};
  for (const [name, value] of Object.entries({ ...other, requestCert: true, rejectUnauthorized: true })) {
    Object.defineProperty(counted, name, {
      enumerable: true,
      get: () => ((reads[name] = (reads[name] ?? 0) + 1) > 1 && name === "rejectUnauthorized" ? false : value),
    });
  }
  await check("options with getters", counted);
  console.log(JSON.stringify(reads));
}
