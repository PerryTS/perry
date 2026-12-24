// The `checkServerIdentity` given to `createConnection` still judges the peer
// behind a proxy when reading the secure context allocates.
import { readFileSync } from "node:fs";
import * as https from "node:https";
import * as net from "node:net";

const fixtures = "tests/parity/node-suite/tls/fixtures/";
const key = readFileSync(`${fixtures}localhost-key.pem`);
const cert = readFileSync(`${fixtures}localhost-cert.pem`);
const listen = async (server: net.Server) => {
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  return (server.address() as net.AddressInfo).port;
};
const origin = https.createServer({ key, cert }, (_req, res) => res.end("ok"));
const port = await listen(origin);
const proxy = net.createServer((client) => {
  client.on("error", () => {});
  client.once("data", () => {
    const upstream = net.connect(port, "127.0.0.1", () => {
      client.write("HTTP/1.1 200 Connection established\r\n\r\n");
      upstream.pipe(client);
      client.pipe(upstream);
    });
    upstream.on("error", () => client.destroy());
    client.on("close", () => upstream.destroy());
  });
});
const url = `http://127.0.0.1:${await listen(proxy)}`;
process.env.NODE_USE_ENV_PROXY = "1";
process.env.HTTPS_PROXY = process.env.https_proxy = url;
process.env.NO_PROXY = process.env.no_proxy = "";

let kept: any[] = [];
let count = 0;
class Pinned extends https.Agent {
  createConnection(options: any, callback: any): any {
    const text = `pinned ${count++}`;
    const own = { ...options, checkServerIdentity: () => new Error(text) };
    Object.defineProperty(own, "secureContext", {
      get() {
        for (let round = 0; round < 4; round++) {
          kept = [];
          for (let i = 0; i < 30000; i++) kept.push({ i, text: "k" + i });
        }
        return undefined;
      },
    });
    // @ts-ignore
    return super.createConnection(own, callback);
  }
}
for (let i = 0; i < 12; i++) {
  await new Promise<void>((resolve) => {
    const agent = new Pinned({ proxyEnv: process.env, ca: cert } as any);
    const done = (text: string) => {
      console.log(text);
      resolve();
    };
    https
      .get({ host: "127.0.0.1", port, servername: "localhost", agent }, (res) => {
        res.resume();
        res.on("end", () => done(`accepted ${res.statusCode}`));
      })
      .on("error", (error) => done(error.message));
  });
}
proxy.close();
origin.closeAllConnections();
origin.close();
