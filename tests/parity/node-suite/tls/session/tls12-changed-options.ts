import * as tls from "node:tls";
import { readFileSync } from "node:fs";

// Node resumes a session under any options, without the check that they ask for.
// Perry makes a full handshake when they are not those of the session, and always with
// a checkServerIdentity.

const read = (name: string) => readFileSync(new URL(`../fixtures/${name}.pem`, import.meta.url));
const pair = { key: read("localhost-key"), cert: read("localhost-cert") };
const version = { minVersion: "TLSv1.2", maxVersion: "TLSv1.2" } as const;
const server = tls.createServer({ ...pair, ...version, ALPNProtocols: ["h2"] }, (socket) => {
  socket.on("error", () => {});
  socket.end();
});
await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
const port = (server.address() as any).port;

const show = (name: string, options: object) =>
  new Promise<Buffer>((done) => {
    const client = tls.connect({ host: "127.0.0.1", servername: "localhost", ca: pair.cert, ...version, port, ...options });
    let session: Buffer;
    client.on("secureConnect", () => {
      session = client.getSession()!;
      console.log(name, client.isSessionReused(), client.authorized, client.alpnProtocol);
    });
    client.on("error", (error: any) => console.log(name, error.code ?? error.message));
    client.on("close", () => done(session));
    client.resume();
  });

const session = await show("first", {});
await show("another ca", { session, ca: read("trust-ca") });
await show("no ca", { session, ca: undefined });
await show("one more ca", { session, ca: [pair.cert, read("trust-ca")] });
await show("rejectUnauthorized: false", { session, rejectUnauthorized: false });
await show("a client certificate", { session, ...pair });
await show("ALPNProtocols", { session, ALPNProtocols: ["h2"] });
await show("another host", { session, host: "localhost", lookup: (_: string, options: any, done: any) =>
  options.all ? done(null, [{ address: "127.0.0.1", family: 4 }]) : done(null, "127.0.0.1", 4) });
await show("checkServerIdentity", { session, checkServerIdentity: () => new Error("refused") });
await show("the same", { session });

let asked = 0;
const checkServerIdentity = () => void asked++;
const checked = await show("with checkServerIdentity", { checkServerIdentity });
await show("the same checkServerIdentity", { session: checked, checkServerIdentity });
console.log("asked", asked);
await show("without checkServerIdentity", { session: checked });
server.close();
