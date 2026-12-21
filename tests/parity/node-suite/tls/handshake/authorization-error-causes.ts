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
const shapes: [string, string, object][] = [
  ["self-signed CA leaf", read("localhost-cert.pem"), {}],
  ["self-signed leaf", read("cause-self-signed-leaf.pem"), {}],
  ["unknown CA, leaf only", read("cause-leaf.pem"), {}],
  ["unknown CA, leaf and root", read("cause-leaf.pem") + ca, {}],
  ["unknown root, leaf and intermediate", read("cause-leaf-by-intermediate.pem") + read("cause-intermediate.pem"), {}],
  ["expired", read("cause-leaf-expired.pem"), { ca }],
  ["trusted", read("cause-leaf.pem"), { ca }],
  ["trusted through intermediate", read("cause-leaf-by-intermediate.pem") + read("cause-intermediate.pem"), { ca }],
  ["name mismatch", read("cause-leaf.pem"), { ca, servername: "example.com" }],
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
