// #17837: a kept TLS connection serves only requests with the same TLS options.
import { readFileSync } from "node:fs";
import * as https from "node:https";

const fixtures = "tests/parity/node-suite/tls/fixtures/";
const key = readFileSync(`${fixtures}localhost-key.pem`);
const cert = readFileSync(`${fixtures}localhost-cert.pem`);
const server = https.createServer({ key, cert }, (q, r) => r.end(String((q.socket as any).servername)));
let n = 0; server.on("secureConnection", () => n++);
await new Promise<void>((d) => server.listen(0, "127.0.0.1", d));
const port = (server.address() as any).port;
const ask = (options: any) =>
  new Promise<string>((done) => {
    const req = https.get({ host: "127.0.0.1", port, ca: cert, ...options }, (res) => {
      let text = "";
      res.on("data", (part) => (text += part));
      res.on("end", () => setTimeout(done, 20, `${text}/${req.reusedSocket}`));
    });
    req.on("error", (error: any) => done(error.code));
  });
const agent = new https.Agent({ keepAlive: true });
const loose = { rejectUnauthorized: false };
console.log("same", await ask({ agent, ...loose }), await ask({ agent, ...loose }), n);
n = 0;
console.log("servername", await ask({ agent, ...loose, servername: "a.test" }), await ask({ agent, ...loose, servername: "b.test" }), await ask({ agent, ...loose, servername: "a.test" }), n);
n = 0;
// Only `rejectUnauthorized` differs from the kept connection for a.test.
console.log("strict after loose", await ask({ agent, servername: "a.test" }), await ask({ agent, ca: undefined, servername: "a.test" }), n);
n = 0;
console.log("ca", await ask({ agent, ...loose, ca: undefined }), await ask({ agent, ...loose, ca: undefined }), n);
n = 0;
console.log("ciphers", await ask({ agent, ...loose, ciphers: "ECDHE-RSA-AES128-GCM-SHA256" }), n);
n = 0;
console.log("client cert", await ask({ agent, ...loose, key, cert }), await ask({ agent, ...loose, key, cert: `${cert}\n` }), await ask({ agent, ...loose }), n);
n = 0;
console.log("default", await ask({ ...loose, servername: "a.test" }), await ask({ ...loose, servername: "a.test" }), await ask({ servername: "a.test" }), n);
process.exit(0);
