// One host and port asked over a kept connection with different trust: a
// connection is reused only by a request that trusts the server in the same way.
// Certificates: tls/fixtures/trust-certs.sh, tls/fixtures/cause-certs.sh.
import { readFileSync } from "node:fs";
import * as https from "node:https";
import type { AddressInfo } from "node:net";

const fixture = "tests/parity/node-suite/tls/fixtures/";
const read = (name: string) => readFileSync(`${fixture}${name}.pem`, "utf8");
const key = read("localhost-key");
const intermediate = read("trust-intermediate");
const expired = read("trust-intermediate-expired");
const ca = read("trust-ca");
const otherCa = read("cause-ca");
const leaf = read("trust-leaf-by-intermediate");

async function round(title: string, cert: string, asks: [string, any][]) {
  const server = https.createServer({ key, cert }, (_req, res) => res.end("ok"));
  server.on("tlsClientError", () => {});
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  const port = (server.address() as AddressInfo).port;
  const agent = new https.Agent({ keepAlive: true });
  for (const [name, options] of asks) {
    const outcome = await new Promise<string>((resolve) => {
      const request = https.get(
        { host: "127.0.0.1", port, servername: "localhost", agent, ...options },
        (res) => {
          const { authorized, authorizationError } = res.socket as any;
          res.resume();
          res.on("end", () =>
            setImmediate(resolve, `reused=${request.reusedSocket} authorized=${authorized} ${authorizationError}`));
        },
      );
      request.on("error", (error: any) => resolve(error.code));
    });
    console.log(`${title}: ${name}: ${outcome}`);
  }
  agent.destroy();
  server.closeAllConnections();
  await new Promise((resolve) => server.close(resolve));
}

const loose = { rejectUnauthorized: false };
const asks: [string, any][] = [
  ["unverified", loose],
  ["unverified again", loose],
  ["strict", {}],
  ["strict with the CA", { ca }],
  ["strict with the CA again", { ca }],
  ["strict with another CA", { ca: otherCa }],
  ["unverified with the CA", { ca, ...loose }],
  ["own check that refuses", { ca, checkServerIdentity: () => new Error("no") }],
  ["another name", { ca, servername: "example.com" }],
  ["unverified at the end", loose],
];
await round("good chain", leaf + intermediate, asks);
await round("expired intermediate", leaf + expired, asks);
