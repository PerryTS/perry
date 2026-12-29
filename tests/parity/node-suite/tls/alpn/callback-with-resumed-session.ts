import { readFileSync } from "node:fs";
import http2 from "node:http2";
import https from "node:https";
import tls from "node:tls";

// ALPNCallback chooses for a client that resumes its session as well, whatever
// it chose for the session before.

const read = (name: string) => readFileSync(new URL(`../fixtures/${name}.pem`, import.meta.url));
const options = { key: read("localhost-key"), cert: read("localhost-cert") };
const servers: [string, (options: any) => any][] = [
  ["tls", (options) => tls.createServer(options)],
  ["https", (options) => https.createServer(options)],
  ["http2", (options) => http2.createSecureServer({ ...options, allowHTTP1: true })],
];
for (const [label, create] of servers) {
  let choice = 0;
  const server = create({ ...options, ALPNCallback: ({ protocols }: any) => protocols[choice] });
  let seen: (socket: any) => void;
  server.on("secureConnection", (socket: any) => {
    socket.on("error", () => {});
    seen(socket);
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  for (const version of ["TLSv1.2", "TLSv1.3"] as const) {
    let session: Buffer | undefined;
    for (choice of [0, 0, 1]) {
      const accepted = new Promise<any>((done) => (seen = done));
      const client = tls.connect({
        host: "127.0.0.1", port: server.address().port, servername: "a.test", rejectUnauthorized: false,
        ALPNProtocols: ["http/1.1", "http/1.0"], minVersion: version, maxVersion: version, session,
      });
      client.on("error", () => {});
      const secured = new Promise<void>((done) => client.once("secureConnect", done));
      const given = new Promise<void>((done) => client.once("session", (it) => {
        session = it;
        done();
      }));
      const [socket] = await Promise.all([accepted, secured]);
      console.log(label, version, choice, socket.isSessionReused(), socket.alpnProtocol, client.alpnProtocol);
      if (!socket.isSessionReused()) await given;
      client.destroy();
    }
  }
  server.close();
}
