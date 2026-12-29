import { readFileSync } from "node:fs";
import http2 from "node:http2";
import https from "node:https";
import tls from "node:tls";

// A client resumes its session with a server whose SNICallback answers another
// context for the same name. The new context did not see the certificate of the
// client, so a resumed client that the first one did not trust stays untrusted.

const read = (name: string) => readFileSync(new URL(`../fixtures/${name}.pem`, import.meta.url));
const key = read("localhost-key");
const cert = read("localhost-cert");
const trusting = (ca: string) => tls.createSecureContext({ key, cert, ca: read(ca) });
const servers: [string, (options: any) => any][] = [
  ["tls", (options) => tls.createServer(options)],
  ["https", (options) => https.createServer(options)],
  ["http2", (options) => http2.createSecureServer({ ...options, allowHTTP1: true })],
];
for (const [label, create] of servers) {
  let ca = "";
  const server = create({
    key, cert, requestCert: true, rejectUnauthorized: false,
    SNICallback: (_: string, answer: any) => answer(null, trusting(ca)),
  });
  let judged: (socket: any) => void;
  server.on("secureConnection", (socket: any) => {
    socket.on("error", () => {});
    judged(socket);
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  for (const version of ["TLSv1.2", "TLSv1.3"] as const) {
    let session: Buffer | undefined;
    const connect = async (by: string) => {
      ca = by;
      const seen = new Promise<any>((done) => (judged = done));
      const client = tls.connect({
        key, cert: read("trust-leaf-ca"), host: "127.0.0.1", port: server.address().port, servername: "a.test",
        rejectUnauthorized: false, ALPNProtocols: ["http/1.1"], minVersion: version, maxVersion: version, session,
      });
      client.on("error", () => {});
      const given = new Promise<void>((done) => client.once("session", (it) => {
        session = it;
        done();
      }));
      const socket = await seen;
      const result = { reused: socket.isSessionReused(), authorized: socket.authorized };
      if (!result.reused) await given;
      client.destroy();
      return result;
    };
    const first = await connect("cause-ca");
    console.log(label, version, "first", first.reused, first.authorized);
    const same = await connect("cause-ca");
    console.log(label, version, "a context with the same ca", same.reused, same.authorized);
    const other = await connect("trust-ca");
    console.log(label, version, "resumed and trusted by another", other.reused && other.authorized);
  }
  server.close();
}
