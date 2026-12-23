import tls from "node:tls";
import { readFileSync } from "node:fs";

// What setKeyCert() in ALPNCallback and the answer of SNICallback choose is for
// the client that asked, also when others connect at the same time.

const read = (name: string) => readFileSync(new URL(`../fixtures/${name}.pem`, import.meta.url));
const key = read("localhost-key");
const own = { key, cert: read("localhost-cert") };
const other = { key, cert: read("api-local-cert") };

const connect = (port: number, protocol: string) =>
  new Promise<string>((done) => {
    let served = "none";
    const client = tls.connect({
      host: "127.0.0.1", port, servername: "same.test", rejectUnauthorized: false, ALPNProtocols: [protocol],
    });
    client.on("secureConnect", () => (served = (client.getPeerCertificate() as any).subject?.CN));
    client.on("data", (name) => (served += ` ${name}`));
    client.on("error", (error: any) => (served = error.code));
    client.on("close", () => done(`${protocol} ${served}`));
  });

let asked = 0;
const servers: [string, any][] = [
  ["ALPNCallback", {
    ALPNCallback({ protocols }: any) {
      if (protocols[0] === "h2") (this as any).setKeyCert(other);
      return protocols[0];
    },
  }],
  ["SNICallback", {
    SNICallback(_name: string, answer: any) {
      answer(null, asked++ % 2 ? null : tls.createSecureContext(other));
    },
  }],
];
for (const [label, callback] of servers) {
  const server = tls.createServer({ ...own, ...callback }, (socket: any) => {
    socket.on("error", () => {});
    socket.end(socket.servername);
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", () => done()));
  const port = (server.address() as any).port;
  console.log(`# ${label}`);
  for (const protocol of ["h2", "http/1.1", "h2", "http/1.1"]) console.log(await connect(port, protocol));
  if (label === "ALPNCallback") {
    const together = ["http/1.1", "h2", "http/1.1", "h2"].map((protocol) => connect(port, protocol));
    console.log("together:", (await Promise.all(together)).join(", "));
  }
  await new Promise<void>((done) => server.close(() => done()));
}
