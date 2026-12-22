// A verifying client's certificate failure carries Node's `code` and
// `message`, on `tls.connect` and on an HTTPS request (#15314). The causes
// whose Node message adds the `--use-system-ca` hint print the code only.
// Certificates: fixtures/cause-certs.sh.
import tls from "node:tls";
import https from "node:https";
import { readFileSync } from "node:fs";

const fixture = new URL("../fixtures/", import.meta.url);
const read = (name: string) => readFileSync(new URL(name, fixture), "utf8");
const key = read("localhost-key.pem");
const ca = read("cause-ca.pem");
const leaf = read("cause-leaf.pem");
const selfSigned = read("localhost-cert.pem");
const cases: [string, string, object, boolean][] = [
  ["self-signed CA leaf", selfSigned, {}, false],
  ["expired", read("cause-leaf-expired.pem"), { ca }, true],
  ["host mismatch", leaf, { ca, servername: "example.com" }, true],
  ["host mismatch, fully qualified", leaf, { ca, servername: "example.com." }, true],
  ["host mismatch, leaf in ca", selfSigned, { ca: selfSigned, servername: "example.com" }, true],
  ["trusted", leaf, { ca }, true],
];

const listen = (server: tls.Server | https.Server) =>
  new Promise<number>((resolve) =>
    server.listen(0, "127.0.0.1", () => resolve((server.address() as any).port)),
  );
const describe = (e: any, withMessage: boolean) =>
  withMessage ? `${e.code}: ${e.message}` : e.code;

for (const [label, cert, extra, withMessage] of cases) {
  const options = extra as any;
  const server = tls.createServer({ key, cert }, (socket) => socket.end());
  const port = await listen(server);
  const viaTls = await new Promise<string>((resolve) => {
    const socket = tls.connect({ host: "127.0.0.1", port, servername: "localhost", ...options });
    socket.on("secureConnect", () => {
      resolve("connected");
      socket.destroy();
    });
    socket.on("error", (e) => resolve(describe(e, withMessage)));
  });
  server.close();

  const web = https.createServer({ key, cert }, (_req, res) => res.end("ok"));
  const webPort = await listen(web);
  const viaHttps = await new Promise<string>((resolve) => {
    const req = https.get(
      { host: "127.0.0.1", port: webPort, path: "/", agent: false, servername: "localhost", ...options },
      (res) => {
        resolve(`status ${res.statusCode}`);
        res.resume();
      },
    );
    req.on("error", (e) => resolve(describe(e, withMessage)));
  });
  web.close();
  console.log(`${label}\n  tls:   ${viaTls}\n  https: ${viaHttps}`);
}
