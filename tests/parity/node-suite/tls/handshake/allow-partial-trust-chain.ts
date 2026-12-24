// With `allowPartialTrustChain` a certificate of `ca` that another one issued
// ends the chain; its own dates and usages still count. A PEM text in `ca` is
// read up to its first broken certificate (#17559). Certificates:
// fixtures/trust-certs.sh and fixtures/cause-certs.sh.
import tls from "node:tls";
import https from "node:https";
import { readFileSync } from "node:fs";

const fixture = new URL("../fixtures/", import.meta.url);
const read = (name: string) => readFileSync(new URL(`${name}.pem`, fixture), "utf8");
const broken = "-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----\n";
const pem = (names: string) =>
  names.split("+").map((name) => (name === "broken" ? broken : read(name))).join("");

const partial = { allowPartialTrustChain: true };
const shapes: [string, string, object?][] = [
  ["trust-intermediate", "trust-leaf-by-intermediate"],
  ["trust-intermediate", "trust-leaf-by-intermediate", partial],
  ["trust-intermediate", "trust-leaf-by-intermediate+trust-intermediate", partial],
  ["trust-intermediate", "trust-leaf-by-intermediate", { allowPartialTrustChain: 0 }],
  ["trust-intermediate", "trust-leaf-by-intermediate", { allowPartialTrustChain: "yes" }],
  ["trust-intermediate", "trust-leaf-by-intermediate", { ...partial, servername: "example.com" }],
  ["trust-ca+trust-intermediate", "trust-leaf-by-intermediate", partial],
  ["trust-ca", "trust-leaf-by-intermediate", partial],
  ["trust-intermediate-expired", "trust-leaf-by-intermediate", partial],
  ["trust-intermediate-no-sign", "trust-leaf-by-intermediate", partial],
  // The server's own certificate, trusted without its issuer.
  ["cause-leaf", "cause-leaf"],
  ["cause-leaf", "cause-leaf", partial],
  ["trust-leaf-ca", "trust-leaf-ca", partial],
  ["cause-leaf-expired", "cause-leaf-expired", partial],
  ["cause-leaf-client-only", "cause-leaf-client-only", partial],
  ["trust-ca", "cause-leaf", partial],
  ["cause-self-signed-leaf", "cause-self-signed-leaf", partial],
  ["trust-ca+broken", "trust-leaf-ca"],
  ["broken+trust-ca", "trust-leaf-ca"],
];

const key = read("localhost-key");
const listen = (server: tls.Server | https.Server) =>
  new Promise<number>((resolve) => {
    server.on("tlsClientError", () => {});
    server.listen(0, "127.0.0.1", () => resolve((server.address() as any).port));
  });
const verdict = (socket: tls.TLSSocket) =>
  socket.authorized ? "authorized" : `not authorized, ${socket.authorizationError}`;

for (const [ca, chain, extra] of shapes) {
  const cert = pem(chain);
  const server = tls.createServer({ key, cert }, (socket) => socket.end());
  const web = https.createServer({ key, cert }, (_req, res) => res.end("ok"));
  const port = await listen(server);
  const webPort = await listen(web);
  console.log(`${chain} trusting ${ca}, ${JSON.stringify(extra ?? {})}`);
  const viaTls = (options: any) =>
    new Promise<string>((resolve) => {
      const socket = tls.connect({ ...options, port }, () => {
        resolve(verdict(socket));
        socket.destroy();
      });
      socket.on("error", (e: any) => resolve(`refused, ${e.code}`));
    });
  const viaHttps = (options: any) =>
    new Promise<string>((resolve) => {
      const req = https.get({ ...options, port: webPort }, (res) => {
        resolve(verdict(res.socket as tls.TLSSocket));
        res.resume();
      });
      req.on("error", (e: any) => resolve(`refused, ${e.code}`));
    });
  for (const rejectUnauthorized of [true, false]) {
    const base = { host: "127.0.0.1", servername: "localhost", rejectUnauthorized };
    const trust = { ca: pem(ca), ...extra };
    const context = tls.createSecureContext(trust as any);
    const agent = new https.Agent(trust as any);
    console.log(`  rejectUnauthorized ${rejectUnauthorized}`);
    console.log(`    tls: ${await viaTls({ ...base, ...trust })}`);
    console.log(`    secureContext: ${await viaTls({ ...base, ...extra, secureContext: context })}`);
    console.log(`    https: ${await viaHttps({ ...base, ...trust, agent: false })}`);
    console.log(`    agent: ${await viaHttps({ ...base, ...extra, agent })}`);
    agent.destroy();
  }
  server.close();
  web.close();
}

// An Agent's options win over the request's, an explicit false included.
{
  const server = https.createServer(
    { key, cert: pem("trust-leaf-by-intermediate") },
    (_req, res) => res.end("ok"),
  );
  const port = await listen(server);
  const ca = pem("trust-intermediate");
  for (const [ofAgent, ofRequest] of [[true, false], [false, true], [undefined, true]]) {
    const own = ofAgent === undefined ? {} : { allowPartialTrustChain: ofAgent };
    const agent = new https.Agent({ ca, keepAlive: true, ...own } as any);
    const outcome = await new Promise<string>((resolve) => {
      const options = { host: "127.0.0.1", port, servername: "localhost", agent };
      https
        .get({ ...options, allowPartialTrustChain: ofRequest } as any, (res) => {
          resolve(verdict(res.socket as tls.TLSSocket));
          res.resume();
        })
        .on("error", (e: any) => resolve(`refused, ${e.code}`));
    });
    console.log(`agent ${ofAgent}, request ${ofRequest}: ${outcome}`);
    agent.destroy();
  }
  server.close();
}

// A secure context decides alone: the connection's own option changes nothing.
{
  const server = tls.createServer({ key, cert: pem("trust-leaf-by-intermediate") }, (socket) =>
    socket.end(),
  );
  const port = await listen(server);
  const ca = pem("trust-intermediate");
  const strict = tls.createSecureContext({ ca });
  const lenient = tls.createSecureContext({ ca, ...partial } as any);
  const connections: [string, object][] = [
    ["strict context, option true", { secureContext: strict, allowPartialTrustChain: true }],
    ["partial context, option false", { secureContext: lenient, allowPartialTrustChain: false }],
    ["partial context, no option", { secureContext: lenient }],
    ["null context, option true", { secureContext: null, ca, allowPartialTrustChain: true }],
  ];
  for (const [name, options] of connections) {
    const outcome = await new Promise<string>((resolve) => {
      const base = { host: "127.0.0.1", port, servername: "localhost" };
      const socket = tls.connect({ ...base, ...options } as any, () => {
        resolve(verdict(socket));
        socket.destroy();
      });
      socket.on("error", (e: any) => resolve(`refused, ${e.code}`));
    });
    console.log(`${name}: ${outcome}`);
  }
  server.close();
}
