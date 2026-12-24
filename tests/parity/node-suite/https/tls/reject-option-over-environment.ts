// parity-node-argv: --no-warnings
// `rejectUnauthorized` wins over NODE_TLS_REJECT_UNAUTHORIZED=0.
import * as fs from "node:fs";
import * as https from "node:https";
import * as tls from "node:tls";
import { once } from "node:events";
import { join } from "node:path";

process.env.NODE_TLS_REJECT_UNAUTHORIZED = "0";

const fixtures = join(import.meta.dirname, "../../tls/fixtures");
const cert = fs.readFileSync(join(fixtures, "localhost-cert.pem"));
const key = fs.readFileSync(join(fixtures, "localhost-key.pem"));
const server = https.createServer({ key, cert }, (_request, response) => response.end("hi"));
server.on("tlsClientError", () => {});
server.listen(0, "127.0.0.1");
await once(server, "listening");
const { port } = server.address() as any;
const target = { host: "127.0.0.1", servername: "localhost", port };

const get = (options: any) =>
  new Promise<string>((done) => {
    const request = https.get({ ...target, ...options }, (response) => {
      const { authorized } = response.socket as any;
      response.resume();
      response.on("end", () => done(`connected, authorized ${authorized}`));
    });
    request.on("error", (error: any) => done(`refused ${error.code}`));
  });
const connect = (options: any) =>
  new Promise<string>((done) => {
    const socket: any = tls.connect({ ...target, ...options }, () => {
      done(`connected, authorized ${socket.authorized}`);
      socket.destroy();
    });
    socket.on("error", (error: any) => done(`refused ${error.code}`));
  });

console.log("no option", await get({ agent: false }));
for (const value of [true, false, undefined, null] as any[]) {
  const options = { rejectUnauthorized: value };
  const label = String(value);
  console.log(label, await get({ agent: false, ...options }));
  console.log(label, "Agent", await get({ agent: new https.Agent(options) }));
}
console.log("true, trusted", await get({ agent: false, rejectUnauthorized: true, ca: cert }));

// Node copies the options: a hidden or inherited one does not count.
for (const value of [true, false]) {
  const hidden = Object.defineProperty({ ...target, agent: false }, "rejectUnauthorized", { value });
  const inherited = Object.assign(Object.create({ rejectUnauthorized: value }), target, { agent: false });
  const getter = { get rejectUnauthorized() { return value; } };
  const send = (options: any) =>
    new Promise<string>((done) => {
      const request = https.get(options, (response) => {
        response.resume();
        response.on("end", () => done("connected"));
      });
      request.on("error", (error: any) => done(`refused ${error.code}`));
    });
  console.log("hidden", value, await send(hidden));
  console.log("inherited", value, await send(inherited));
  console.log("getter", value, await send({ ...target, agent: false, ...getter }));
  process.env.NODE_TLS_REJECT_UNAUTHORIZED = "1";
  console.log("verified, hidden", value, await send(hidden));
  process.env.NODE_TLS_REJECT_UNAUTHORIZED = "0";
}

// The option of the Agent wins over the one of the request.
for (const agent of [true, false, undefined]) {
  for (const request of [true, false, undefined]) {
    const options = { agent: new https.Agent({ rejectUnauthorized: agent }), rejectUnauthorized: request };
    console.log("Agent", agent, "request", request, await get(options));
  }
}

// A connection or session that nobody verified is not used again.
const agent = new https.Agent({ keepAlive: true });
for (const options of [{}, { rejectUnauthorized: true }, { rejectUnauthorized: false }, {}]) {
  console.log("kept", JSON.stringify(options), await get({ agent, ...options }));
}
agent.destroy();

// The variable is read at each request.
process.env.NODE_TLS_REJECT_UNAUTHORIZED = "1";
console.log("verified, no option", await get({ agent: false }));
console.log("verified, false", await get({ agent: false, rejectUnauthorized: false }));
process.env.NODE_TLS_REJECT_UNAUTHORIZED = "0";
console.log("not verified, no option", await get({ agent: false }));

console.log("tls.connect true", await connect({ rejectUnauthorized: true }));
console.log("tls.connect false", await connect({ rejectUnauthorized: false }));
const status = await fetch(`https://localhost:${port}`).then((response) => response.status);
console.log("fetch", status);
server.close();
server.closeAllConnections();
