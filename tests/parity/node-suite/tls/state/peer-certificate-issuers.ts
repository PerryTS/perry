// The certificate object and its chain of `issuerCertificate`, as
// `getPeerCertificate()` returns it and as `checkServerIdentity` receives it,
// on `tls.connect` and HTTPS. Certificates: fixtures/trust-certs.sh,
// fixtures/strict-certs.sh, fixtures/shape-certs.sh and fixtures/issuer-certs.sh.
import { X509Certificate } from "node:crypto";
import https from "node:https";
import tls from "node:tls";
import { readFileSync } from "node:fs";

const fixture = new URL("../fixtures/", import.meta.url);
const read = (name: string) => readFileSync(new URL(`${name}.pem`, fixture), "utf8");
const key = read("localhost-key");
const leaf = read("trust-leaf-by-intermediate");
const intermediate = read("trust-intermediate");
const noSign = read("trust-intermediate-no-sign");
const ca = read("trust-ca");
const selfSigned = read("localhost-cert");
const mayNotSign = read("shape-may-not-sign");
const other = read("cause-ca");
const renewedLeaf = read("issuer-leaf-renewed");
const expired = read("issuer-expired");
const renewed = read("issuer-renewed");

const shapes: [string, string, any][] = [
  ["root not sent, in ca", leaf + intermediate, { ca }],
  ["root not sent, unknown", leaf + intermediate, {}],
  ["root sent, unknown", leaf + intermediate + ca, {}],
  ["root sent out of order", leaf + ca + intermediate, { ca }],
  ["unrelated certificate sent", leaf + other + intermediate, { ca }],
  ["intermediate not sent, in ca", leaf, { ca: [intermediate, ca] }],
  ["intermediate not sent, alone in ca", leaf, { ca: [other, intermediate] }],
  ["leaf alone", leaf, {}],
  ["issuer that may not sign", leaf + noSign, { ca }],
  ["CA:TRUE leaf", read("trust-leaf-ca"), { ca }],
  ["28-byte serial number", read("trust-leaf-long-serial"), { ca: read("trust-ca-long-serial") }],
  ["version 1", read("trust-leaf-v1"), { ca }],
  ["unreadable intermediate", read("strict-leaf") + read("strict-middle-key-id"), { ca: read("strict-root") }],
  ["path length over 255", read("strict-leaf-long-path"), { ca: read("strict-long-path") }],
  ...["with", "without", "rsa"].map((ids): [string, string, any] => [
    `CA key change (${ids})`, read(`strict-rollover-${ids}`) + read(`strict-new-${ids}`), { ca: read(`strict-old-${ids}`) },
  ]),
  ...["name", "name-utf8", "name-other-case"].map((issuer): [string, string, any] => [
    `CA name in another form (${issuer})`, read("issuer-leaf-name"), { ca: read(`issuer-${issuer}`) },
  ]),
  // One name and one key: only the validity tells which of them is the issuer.
  ["renewed root, then expired", renewedLeaf, { ca: [renewed, expired] }],
  ["expired root, then renewed", renewedLeaf, { ca: [expired, renewed] }],
  ["expired root alone", renewedLeaf, { ca: expired }],
  ["both roots sent, in ca", renewedLeaf + renewed + expired, { ca: [expired, renewed] }],
  ["both roots sent, expired first", renewedLeaf + expired + renewed, { ca: [expired, renewed] }],
  ["self-signed, in ca", selfSigned, { ca: selfSigned }],
  ["self-signed, unknown", selfSigned, {}],
  ["self-signed that may not sign, in ca", mayNotSign, { ca: mayNotSign }],
  ["self-signed that may not sign, unknown", mayNotSign, {}],
];

const walk = (peer: any) => {
  const seen: string[] = [];
  for (let at = peer; at; at = at.issuerCertificate) {
    seen.push(`${at.subject?.CN} ${at.fingerprint256?.slice(0, 11)}`);
    if (at.issuerCertificate === at) return `${seen.join(" < ")} < itself`;
    if (seen.length > 6) return "endless";
  }
  return seen.join(" < ");
};
const plain = (peer: any) => JSON.stringify(peer, (name, value) => (name === "issuerCertificate" ? undefined : value));

const listen = (server: any) =>
  new Promise<number>((resolve) => server.listen(0, "127.0.0.1", () => resolve(server.address().port)));

function connect(kind: string, options: any): Promise<any> {
  return new Promise((resolve) => {
    const seen: any = {};
    const check = (_host: string, peer: any) => void (seen.callback = peer);
    const done = (socket: any) => {
      seen.detailed = socket.getPeerCertificate(true);
      seen.brief = socket.getPeerCertificate();
      seen.falsy = ["", 0, NaN, null].some((detailed) => "issuerCertificate" in socket.getPeerCertificate(detailed));
      resolve(seen);
    };
    const all = { host: "127.0.0.1", servername: "localhost", rejectUnauthorized: false, checkServerIdentity: check, ...options };
    const failed = (error: any) => resolve({ error: error.code });
    if (kind === "tls") {
      const socket = tls.connect(all, () => (done(socket), socket.destroy()));
      socket.on("error", failed);
    } else {
      const request = https.get({ agent: false, ...all }, (response) => (done(response.socket), response.resume()));
      request.on("error", failed);
    }
  });
}

for (const [label, cert, options] of shapes) {
  const servers: [string, any][] = [
    ["tls", tls.createServer({ key, cert }, (socket) => { socket.on("error", () => {}); socket.end(); })],
    ["https", https.createServer({ key, cert }, (_request, response) => response.end("ok"))],
  ];
  for (const [kind, server] of servers) {
    const { error, callback, detailed, brief, falsy } = await connect(kind, { port: await listen(server), ...options });
    if (error) {
      console.log(kind, label, error);
    } else {
      console.log(kind, label, "|", walk(detailed), "| callback", callback ? walk(callback) === walk(detailed) : "not asked");
      console.log(" ", Object.keys(detailed).join(), "| brief", "issuerCertificate" in brief, falsy, plain(brief) === plain(detailed));
      if (kind === "tls") console.log(" ", plain(brief));
    }
    server.close();
  }
}

// Perry cannot check what these keys sign, so only the object is compared.
for (const kind of ["pss", "brainpool"]) {
  const issuer = read(`issuer-${kind}`);
  const server = tls.createServer({ key, cert: read(`issuer-leaf-${kind}`) + issuer }, (socket) => socket.on("error", () => {}));
  server.on("tlsClientError", () => {});
  const { detailed } = await connect("tls", { port: await listen(server), ca: issuer });
  console.log(kind, walk(detailed), plain(detailed.issuerCertificate));
  server.close();
}

// A callback that pins the server's or its root's fingerprint.
const pinned = https.createServer({ key, cert: leaf + intermediate }, (_request, response) => response.end("ok"));
const port = await listen(pinned);
const root = (peer: any) => {
  while (peer.issuerCertificate && peer.issuerCertificate !== peer) peer = peer.issuerCertificate;
  return peer.fingerprint256;
};
const pins: [string, (peer: any) => boolean][] = [
  ["root", (peer) => root(peer) === tlsFingerprint(ca)],
  ["server", (peer) => peer.fingerprint256 === tlsFingerprint(leaf)],
  ["another server", (peer) => peer.fingerprint256 === tlsFingerprint(selfSigned)],
];
function tlsFingerprint(pem: string) {
  return new X509Certificate(pem).fingerprint256;
}
for (const [label, matches] of pins) {
  const outcome = await new Promise((resolve) => {
    const checkServerIdentity = (_host: string, peer: any) => (matches(peer) ? undefined : new Error("pin does not match"));
    const request = https.get({ host: "127.0.0.1", port, servername: "localhost", ca, agent: false, checkServerIdentity }, (response) => {
      response.resume();
      resolve(response.statusCode);
    });
    request.on("error", (error) => resolve(error.message));
  });
  console.log("pinned to the", label, outcome);
}
pinned.close();
