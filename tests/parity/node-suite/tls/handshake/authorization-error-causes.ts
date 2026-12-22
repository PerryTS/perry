// `authorizationError` names OpenSSL's verification cause when
// `rejectUnauthorized: false` lets the handshake finish, on `tls.connect` and
// on an HTTPS request's socket (#15314). Certificates: fixtures/cause-certs.sh.
import tls from "node:tls";
import https from "node:https";
import { readFileSync } from "node:fs";

const fixture = new URL("../fixtures/", import.meta.url);
const read = (name: string) => readFileSync(new URL(name, fixture), "utf8");
const key = read("localhost-key.pem");
const ca = read("cause-ca.pem");
const selfSigned = read("localhost-cert.pem");
const expired = read("cause-leaf-expired.pem");
const intermediate = read("cause-intermediate.pem");
const byIntermediate = read("cause-leaf-by-intermediate.pem");
const byTwin = read("cause-leaf-by-twin-b.pem");
const twinA = read("cause-twin-a.pem");
const twinB = read("cause-twin-b.pem");
const clientOnly = read("cause-leaf-client-only.pem");
const elsewhere = { ca, servername: "example.com" };
const accepts = () => undefined;
const refuses = () => Object.assign(new Error("refused"), { code: "E_REFUSED" });
const shapes: [string, string, object][] = [
  ["self-signed CA leaf", selfSigned, {}],
  ["self-signed leaf", read("cause-self-signed-leaf.pem"), {}],
  ["unknown CA, leaf only", read("cause-leaf.pem"), {}],
  ["unknown CA, leaf and root", read("cause-leaf.pem") + ca, {}],
  ["unknown root, leaf and intermediate", byIntermediate + intermediate, {}],
  ["expired", expired, { ca }],
  ["trusted", read("cause-leaf.pem"), { ca }],
  ["trusted through intermediate", byIntermediate + intermediate, { ca }],
  ["name mismatch", read("cause-leaf.pem"), elsewhere],
  ["self-signed leaf and unrelated root", read("cause-self-signed-leaf.pem") + ca, {}],
  ["unknown CA, leaf and unrelated root", read("cause-leaf.pem") + selfSigned, {}],
  ["unknown CA, root before intermediate", byIntermediate + ca + intermediate, {}],
  ["two issuers with one name, other first", byTwin + twinA + twinB + ca, {}],
  ["two issuers with one name, own first", byTwin + twinB + twinA + ca, {}],
  ["another issuer with the same name", byTwin + twinA + ca, {}],
  ["two issuers with one name, trusted", byTwin + twinA + twinB, { ca }],
  ["client-only certificate", clientOnly, { ca }],
  ["client-only certificate, name mismatch", clientOnly, elsewhere],
  ["leaf in ca", selfSigned, { ca: selfSigned }],
  ["leaf in ca, name mismatch", selfSigned, { ca: selfSigned, servername: "example.com" }],
  ["leaf in ca, expired", expired, { ca: expired }],
  ["issued leaf in ca without its issuer", read("cause-leaf.pem"), { ca: read("cause-leaf.pem") }],
  ["name mismatch, callback accepts", read("cause-leaf.pem"), { ...elsewhere, checkServerIdentity: accepts }],
  ["trusted, callback refuses", read("cause-leaf.pem"), { ca, checkServerIdentity: refuses }],
  ["unknown CA, callback accepts", read("cause-leaf.pem"), { checkServerIdentity: accepts }],
];

const listen = (server: tls.Server | https.Server) =>
  new Promise<number>((resolve) =>
    server.listen(0, "127.0.0.1", () => resolve((server.address() as any).port)),
  );

for (const [label, cert, options] of shapes) {
  const server = tls.createServer({ key, cert }, (socket) => socket.end());
  const port = await listen(server);
  const viaTls = await new Promise<string>((resolve) => {
    const socket = tls.connect({
      host: "127.0.0.1", port, servername: "localhost", rejectUnauthorized: false, ...options,
    });
    socket.on("secureConnect", () => {
      resolve(`${socket.authorized} ${socket.authorizationError}`);
      socket.destroy();
    });
    socket.on("error", (e: any) => resolve(`error ${e.code}`));
  });
  server.close();

  const web = https.createServer({ key, cert }, (_req, res) => res.end("ok"));
  const webPort = await listen(web);
  const viaHttps = await new Promise<string>((resolve) => {
    const req = https.get({
      host: "127.0.0.1", port: webPort, path: "/", agent: false,
      servername: "localhost", rejectUnauthorized: false, ...options,
    }, (res) => {
      const socket = res.socket as tls.TLSSocket;
      resolve(`${res.statusCode} ${socket.authorized} ${socket.authorizationError}`);
      res.resume();
    });
    req.on("error", (e: any) => resolve(`error ${e.code}`));
  });
  web.close();
  console.log(`${label}: tls ${viaTls}; https ${viaHttps}`);
}

// `servername: ""` sends no SNI; the URL host is still the name to verify.
const plain = https.createServer({ key, cert: read("cause-leaf.pem") }, (_req, res) => res.end("ok"));
const plainPort = await listen(plain);
for (const host of ["localhost", "example.com"]) {
  const verdict = await new Promise<string>((resolve) => {
    const req = https.get({
      host, port: plainPort, path: "/", agent: false, servername: "", ca, rejectUnauthorized: false,
      lookup: (_host: string, options: any, done: any) =>
        options.all ? done(null, [{ address: "127.0.0.1", family: 4 }]) : done(null, "127.0.0.1", 4),
    }, (res) => {
      const socket = res.socket as tls.TLSSocket;
      resolve(`${socket.authorized} ${socket.authorizationError}`);
      res.resume();
    });
    req.on("error", (e: any) => resolve(`error ${e.code}`));
  });
  console.log(`no SNI, ${host}: ${verdict}`);
}
plain.close();
