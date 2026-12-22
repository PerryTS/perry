// What must not make a client's certificate check laxer (#17559): extensions
// that cannot be read, a CA that changed its key, wildcards, and values of `ca`
// that hold no certificate. On `tls.connect` and HTTPS.
// Certificates: fixtures/strict-certs.sh.
import { X509Certificate } from "node:crypto";
import https from "node:https";
import tls from "node:tls";
import { readFileSync } from "node:fs";

const fixture = new URL("../fixtures/", import.meta.url);
const read = (name: string) => readFileSync(new URL(`${name}.pem`, fixture), "utf8");
const strict = (name: string) => read(`strict-${name}`);
const key = read("localhost-key");
const [root, middle, leaf] = [strict("root"), strict("middle"), strict("leaf")];

const listen = (server: any) =>
  new Promise<number>((resolve) => server.listen(0, "127.0.0.1", () => resolve(server.address().port)));

const viaTls = (options: any) => new Promise<string>((resolve) => {
  try {
    const socket = tls.connect(options, () => {
      resolve(`${socket.authorized} ${socket.authorizationError}`);
      socket.destroy();
    });
    socket.on("error", (error: any) => resolve(error.code));
  } catch (error: any) {
    resolve(`throws ${error.code}`);
  }
});
const viaHttps = (options: any) => new Promise<string>((resolve) => {
  try {
    const request = https.get({ agent: false, ...options }, (response) => {
      const socket: any = response.socket;
      resolve(`${socket.authorized} ${socket.authorizationError}`);
      response.resume();
    });
    request.on("error", (error: any) => resolve(error.code));
  } catch (error: any) {
    resolve(`throws ${error.code}`);
  }
});

const servers = async (cert: string) => {
  const viaTlsServer = tls.createServer({ key, cert }, (socket) => { socket.on("error", () => {}); socket.end(); });
  const viaHttpsServer = https.createServer({ key, cert }, (_request, response) => response.end("ok"));
  for (const server of [viaTlsServer, viaHttpsServer]) server.on("tlsClientError", () => {});
  const ports = [await listen(viaTlsServer), await listen(viaHttpsServer)];
  return { ports, close: () => (viaTlsServer.close(), viaHttpsServer.close()) };
};
const base = { host: "127.0.0.1", servername: "localhost" };

const shapes: [string, string, any][] = [
  ["readable", leaf + middle, root],
  ["path length over 255", strict("leaf-long-path"), strict("long-path")],
];
for (const what of ["key-usage", "constraints", "extended-usage", "key-id", "authority", "names"]) {
  const bad = strict(`middle-${what}`);
  shapes.push(
    [`intermediate, unreadable ${what}`, leaf + bad, root],
    [`intermediate, unreadable ${what}, in ca`, leaf, bad + root],
    [`intermediate, unreadable ${what}, alone in ca`, leaf, bad],
    [`intermediate, unreadable ${what}, sent before a good one`, leaf + bad + middle, root],
  );
}
for (const what of ["key-usage", "constraints", "extended-usage", "key-id", "authority", "alternatives"]) {
  shapes.push([`leaf, unreadable ${what}`, strict(`leaf-${what}`) + middle, root]);
}
for (const ids of ["with", "without", "rsa"]) {
  const [server, now, before] = [strict(`rollover-${ids}`), strict(`new-${ids}`), strict(`old-${ids}`)];
  shapes.push(
    [`CA key change (${ids}), new one sent, old one trusted`, server + now, before],
    [`CA key change (${ids}), both sent, old one trusted`, server + now + before, before],
    [`CA key change (${ids}), both trusted`, server, [before, now]],
    [`CA key change (${ids}), both trusted, new one first`, server, [now, before]],
    [`CA key change (${ids}), new one trusted`, server, now],
    [`CA key change (${ids}), new one sent, nothing trusted`, server + now, middle],
  );
}
for (const [label, cert, ca] of shapes) {
  const { ports, close } = await servers(cert);
  const overTls = await viaTls({ ...base, port: ports[0], ca });
  const overHttps = await viaHttps({ ...base, port: ports[1], ca });
  console.log(`${label}: ${overTls}; https ${overHttps}`);
  close();
}

// Certificates that only OpenSSL's reading accepts.
for (const cert of strict("readable").split(/(?<=-----END CERTIFICATE-----\n)/)) {
  const { ports, close } = await servers(cert + middle);
  const { subjectaltname, infoAccess } = new X509Certificate(cert).toLegacyObject() as any;
  const names = JSON.stringify([subjectaltname, infoAccess]);
  const localhost = await viaTls({ ...base, port: ports[0], ca: root });
  const other = await viaHttps({ ...base, port: ports[1], ca: root, servername: "loalhost" });
  console.log(`${names}: ${localhost}; loalhost ${other}`);
  close();
}

const good = await servers(leaf + middle);
const values: [string, any][] = [
  ["0", 0], ["NaN", NaN], ["false", false], ["null", null], ["undefined", undefined], ["empty text", ""], ["[]", []],
  ["[root]", [root]], ["[empty text]", [""]], ["Buffer", Buffer.from(root)], ["empty Buffer", Buffer.alloc(0)],
];
for (const [label, ca] of values) {
  const overTls = await viaTls({ ...base, port: good.ports[0], ca });
  const overHttps = await viaHttps({ ...base, port: good.ports[1], ca });
  console.log(`ca: ${label}: ${overTls}; https ${overHttps}`);
}

good.close();

// Names: every certificate against every host.
const hosts = [
  "a.com", "example.com", "a.example.com", "A.Example.COM", "a.example.com.", "ba.example.com", "b.a.example.com",
  "xn--a.example.com", "a.b.com", "com", "localhost",
];
for (const [kind, bundle] of [["Common Name", "common-names"], ["DNS name", "dns-names"]]) {
  for (const cert of strict(bundle).split(/(?<=-----END CERTIFICATE-----\n)/)) {
    const server = tls.createServer({ key, cert }, (socket) => { socket.on("error", () => {}); socket.end(); });
    server.on("tlsClientError", () => {});
    const port = await listen(server);
    let subject = "";
    const probe = tls.connect({ ...base, port, rejectUnauthorized: false });
    await new Promise<void>((resolve) => probe.on("secureConnect", () => resolve()));
    subject = JSON.stringify(kind === "DNS name" ? probe.getPeerCertificate().subjectaltname : probe.getPeerCertificate().subject.CN);
    probe.destroy();
    const accepted: string[] = [];
    const codes = new Set<string>();
    for (const servername of hosts) {
      const outcome = await viaTls({ ...base, port, ca: root, servername });
      if (outcome.startsWith("true")) accepted.push(servername);
      else codes.add(outcome.split(" ")[0]);
    }
    console.log(`${kind} ${subject}: accepts [${accepted.join(" ")}], else ${[...codes].join()}`);
    server.close();
  }
}
