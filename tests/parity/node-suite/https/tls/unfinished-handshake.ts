import * as https from "node:https";
import * as net from "node:net";
import { unfinishedHandshakes } from "../../tls/fixtures/unfinished-handshake.js";

await unfinishedHandshakes((options: any) => https.createServer(options, (_request, response) => response.end()));

// The server stops counting such a client.
const server = https.createServer({ handshakeTimeout: 200 });
const count = () => new Promise<number>((done) => server.getConnections((_error, open) => done(open)));
const refused = new Promise((done) => server.on("tlsClientError", done));
await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
const client = net.connect((server.address() as net.AddressInfo).port, "127.0.0.1");
const closed = new Promise((done) => client.on("close", done));
client.resume();
await new Promise((done) => client.on("connect", () => setTimeout(done, 50)));
console.log("while it waits:", await count());
await Promise.all([refused, closed]);
for (let tries = 0; tries < 300 && (await count()) > 0; tries++) {
  await new Promise((done) => setTimeout(done, 10));
}
console.log("after:", await count());
server.close();
