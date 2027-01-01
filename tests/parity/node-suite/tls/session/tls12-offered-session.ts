import * as tls from "node:tls";
import { readFileSync } from "node:fs";

// What a TLS 1.2 client makes of the session it is given, where Node and Perry agree.

const read = (name: string) => readFileSync(new URL(`../fixtures/${name}.pem`, import.meta.url));
const pair = { key: read("localhost-key"), cert: read("localhost-cert") };
const version = { minVersion: "TLSv1.2", maxVersion: "TLSv1.2" } as const;
const start = () =>
  new Promise<tls.Server>((done) => {
    const server = tls.createServer({ ...pair, ...version }, (socket) => {
      socket.on("error", () => {});
      socket.end();
    });
    server.listen(0, "127.0.0.1", () => done(server));
  });

const connect = (server: tls.Server, options: object) =>
  new Promise<{ result: unknown[]; session?: Buffer; after: unknown }>((done) => {
    const port = (server.address() as any).port;
    const client = tls.connect({ host: "127.0.0.1", servername: "localhost", ca: pair.cert, ...version, port, ...options });
    let result: unknown[] = [];
    let session: Buffer | undefined;
    client.on("secureConnect", () => {
      session = client.getSession();
      result = [client.isSessionReused(), client.authorized, Buffer.isBuffer(session), client.getSession()!.equals(session!)];
    });
    client.on("error", (error: any) => (result = [error.code]));
    client.on("close", () => done({ result, session, after: client.getSession() }));
    client.resume();
  });

const server = await start();
const other = await start();
const show = async (name: string, options: object, to = server) => {
  const { result, session, after } = await connect(to, options);
  console.log(name, ...result, after);
  return session!;
};

const session = await show("first", {});
const second = await show("again", { session });
await show("a third time", { session });
await show("the session of a resumed one", { session: second });
await show("as latin1", { session: session.toString("latin1") });
await show("undefined", { session: undefined });
await show("empty", { session: Buffer.alloc(0) });

const damaged = Buffer.from(session);
damaged[10] ^= 255;
await show("damaged", { session: damaged });
await show("cut", { session: session.subarray(0, 9) });
await show("a text", { session: "no session" });
await show("of another server", { session }, other);
await show("still good", { session });

await show("another servername", { session, servername: "example.org" });
const unverified = await show("not rejected", { ca: undefined, rejectUnauthorized: false });
await show("not rejected, again", { session: unverified, ca: undefined, rejectUnauthorized: false });
await show("not rejected, then rejected", { session: unverified, ca: undefined });

for (const session of [5, {}, true]) {
  try {
    tls.connect({ port: 1, session } as any);
    console.log("accepted", session);
  } catch (error: any) {
    console.log(error.name, error.code, error.message);
  }
}
server.close();
other.close();
