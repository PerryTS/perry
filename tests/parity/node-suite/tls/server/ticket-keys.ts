import * as tls from "node:tls";
import * as https from "node:https";
import * as http2 from "node:http2";
import { readFileSync } from "node:fs";

// The ticket keys and the open connections of each kind of server.

const read = (name: string) => readFileSync(new URL(`../fixtures/${name}.pem`, import.meta.url), "utf8");
const pair = { key: read("localhost-key"), cert: read("localhost-cert"), maxVersion: "TLSv1.2" } as const;

const attempt = (name: string, run: () => any) => {
  try {
    console.log(name, run());
  } catch (error: any) {
    console.log(name, error.name, error.code, error.message);
  }
};
const kinds: Record<string, (options: any) => any> = {
  tls: (options) => tls.createServer(options, (socket) => socket.on("error", () => {}).end("x")),
  https: (options) => https.createServer(options),
  http2: (options) => http2.createSecureServer({ ...options, allowHTTP1: true }),
};
const listen = (server: any) => new Promise<number>((done) => server.listen(0, "127.0.0.1", () => done(server.address().port)));

console.log(Object.keys(tls.Server.prototype).join());
for (const name of ["getTicketKeys", "setTicketKeys", "_getServerData", "_setServerData", "getConnections"]) {
  console.log(name, typeof (https.Server.prototype as any)[name], (https.Server.prototype as any)[name].length);
}

for (const kind in kinds) {
  const make = (options = {}) => kinds[kind]({ ...pair, ...options });
  const [one, two] = [make(), make()];
  const random = one.getTicketKeys();
  console.log(kind, random.length, random.equals(one.getTicketKeys()), random.equals(two.getTicketKeys()));
  random.fill(0);
  console.log(kind, "a copy", !random.equals(one.getTicketKeys()));

  const given = make({ ticketKeys: Buffer.alloc(48, 7), sessionTimeout: 60 });
  console.log(kind, given.getTicketKeys().toString("hex").slice(0, 4), JSON.stringify(given._getServerData()).length);
  given.setSecureContext(pair);
  console.log(kind, "kept", given.getTicketKeys()[0]);
  given.setSecureContext({ ...pair, ticketKeys: Buffer.alloc(48, 8) });
  console.log(kind, "replaced", given.getTicketKeys()[0]);
  attempt(kind, () => given.setTicketKeys(Buffer.alloc(48, 9)));
  two._setServerData(given._getServerData());
  console.log(kind, "shared", two.getTicketKeys()[0]);

  for (const keys of [undefined, "a", 1, new ArrayBuffer(48), Buffer.alloc(3)]) {
    attempt(kind, () => given.setTicketKeys(keys));
    attempt(kind, () => given._setServerData({ ticketKeys: keys }));
    attempt(kind, () => make({ ticketKeys: keys }) && "made");
  }
  attempt(kind, () => make({ ticketKeys: null, sessionTimeout: null }) && "made");
  for (const sessionTimeout of [-1, 1.5, "a", {}]) attempt(kind, () => make({ sessionTimeout }));
  console.log(kind, given.getTicketKeys()[0]);

  const count = await new Promise((done) => {
    console.log(kind, two.getConnections((error: any, count: number) => done([error, count])) === two);
  });
  console.log(kind, count);
  attempt(kind, () => two.getConnections());
  two.setTicketKeys(Buffer.alloc(48, 4));
  attempt(kind, () => two._setServerData({ ticketKeys: "zz".repeat(48) }));
  console.log(kind, "after a text that is not hexadecimal", two.getTicketKeys()[0]);
  await new Promise((done) => two.getConnections(new Proxy(done, {})));
}

// Open connections count, those of a plain http2 server too.
for (const [kind, server] of [
  ["tls", tls.createServer(pair, (socket) => socket.on("error", () => {}))],
  ["https", https.createServer(pair)],
  ["http2", http2.createSecureServer({ ...pair, allowHTTP1: true })],
] as [string, any][]) {
  const port = await listen(server);
  const sockets = await Promise.all(
    [1, 2].map(
      () =>
        new Promise<tls.TLSSocket>((done) => {
          const socket = tls.connect({ host: "127.0.0.1", port, rejectUnauthorized: false }, () => done(socket));
        }),
    ),
  );
  const counted = () => new Promise((done) => server.getConnections((_: any, count: number) => done(count)));
  console.log(kind, "open", await counted());
  await new Promise<void>((done) => {
    server.close(() => done());
    for (const socket of sockets) socket.destroy();
  });
  console.log(kind, "closed", await counted());
}
const plain = http2.createServer();
plain.getConnections((error, count) => console.log("plain", error, count));
