import * as tls from "node:tls";
import * as https from "node:https";
import * as http2 from "node:http2";
import { spawn } from "node:child_process";
import { readFileSync } from "node:fs";

// Which sessions a server still resumes after its context or its ticket keys
// change. The client is Node in both arms, so it reports what really happened.

const client = `
const tls = require("node:tls");
const sessions = {};
require("node:readline").createInterface({ input: process.stdin }).on("line", (line) => {
  const { id, name, port, version, secureOptions } = JSON.parse(line);
  const answer = (result) => console.log(JSON.stringify([id, result]));
  const socket = tls.connect({
    host: "127.0.0.1", port, rejectUnauthorized: false, ALPNProtocols: ["h2", "http/1.1"],
    minVersion: version, maxVersion: version, secureOptions, session: sessions[name],
  });
  socket.on("error", (error) => answer(error.code));
  let connected = false;
  // TLS 1.3 sends the session after the handshake, if at all, and a loaded machine sends it late.
  const finish = (none) => {
    if (socket.destroyed || !connected || !(sessions[name] || none)) return;
    answer(socket.isSessionReused());
    socket.destroy();
  };
  socket.on("session", (session) => {
    if (socket.destroyed) return;
    sessions[name] = session;
    finish();
  });
  socket.on("secureConnect", () => {
    connected = true;
    finish();
    setTimeout(finish, 3000, true);
  });
});
`;
const child = spawn("node", ["-e", client], { stdio: ["pipe", "pipe", "inherit"] });
const waiting = new Map<number, (result: unknown) => void>();
let rest = "";
child.stdout.on("data", (data) => {
  const lines = (rest + data).split("\n");
  rest = lines.pop()!;
  for (const line of lines) {
    const [id, result] = JSON.parse(line);
    waiting.get(id)!(result);
  }
});
let ids = 0;
const connect = (request: object) =>
  new Promise<unknown>((done) => {
    const id = ids++;
    waiting.set(id, done);
    child.stdin.write(JSON.stringify({ id, ...request }) + "\n");
  });

const read = (name: string) => readFileSync(new URL(`../fixtures/${name}.pem`, import.meta.url), "utf8");
const pair = { key: read("localhost-key"), cert: read("localhost-cert") };
const keys = (byte: number) => Buffer.alloc(48, byte);
const later = (ms: number) => new Promise<void>((done) => setTimeout(done, ms));
const quiet = (socket: any) => socket.on("error", () => {});
const kinds: Record<string, (options: any) => any> = {
  tls: (options) => tls.createServer({ ...options, ALPNProtocols: ["h2"] }, quiet),
  https: (options) => https.createServer(options),
  http2: (options) => http2.createSecureServer(options),
};

type Case = { options?: object; before?: (server: any) => void; change?: (server: any) => void; wait?: boolean; client?: object };
const set = (options = {}) => (server: any) => server.setSecureContext({ ...pair, ...options });
const cases: Record<string, Case> = {
  "no change": {},
  "setSecureContext": { change: set() },
  "setSecureContext, ticketKeys": { change: set({ ticketKeys: keys(1) }) },
  "setSecureContext, the same ticketKeys": { change: (server) => set({ ticketKeys: server.getTicketKeys() })(server) },
  "ticketKeys of createServer, setSecureContext": { options: { ticketKeys: keys(2) }, change: set() },
  "ticketKeys of setSecureContext, setSecureContext": { before: set({ ticketKeys: keys(3) }), change: set() },
  "setTicketKeys": { change: (server) => server.setTicketKeys(keys(4)) },
  "setTicketKeys, the same": { change: (server) => server.setTicketKeys(server.getTicketKeys()) },
  "setTicketKeys, setSecureContext": { before: (server) => server.setTicketKeys(keys(5)), change: set() },
  "ticketKeys, setTicketKeys, setSecureContext": {
    options: { ticketKeys: keys(6) },
    change: (server) => (server.setTicketKeys(keys(7)), set()(server)),
  },
  "a wait": { wait: true },
  "sessionTimeout 1 of createServer": { options: { sessionTimeout: 1 }, wait: true },
  "sessionTimeout 0 of createServer": { options: { sessionTimeout: 0 }, wait: true },
  "sessionTimeout 1 of setSecureContext": { before: set({ sessionTimeout: 1 }), wait: true },
  "sessionTimeout 0 of setSecureContext": { before: set({ sessionTimeout: 0 }), wait: true },
  "sessionTimeout 1, then 0": { options: { sessionTimeout: 1 }, before: set({ sessionTimeout: 0 }), wait: true },
  "sessionTimeout 1, then none": { options: { sessionTimeout: 1 }, before: set(), wait: true },
  "sessionTimeout 1, then 60": { options: { sessionTimeout: 1 }, before: set({ sessionTimeout: 60 }), wait: true },
  "a client without tickets": { client: { secureOptions: 1 << 14 } },
};

const run = async (kind: string, version: string, name: string) => {
  const { options, before, change, wait, client } = cases[name];
  const server = kinds[kind]({ ...pair, ...options });
  try {
    before?.(server);
    const port = await new Promise<number>((done) => server.listen(0, "127.0.0.1", () => done(server.address().port)));
    const request = { name: `${kind} ${version} ${name}`, port, version, ...client };
    const first = await connect(request);
    change?.(server);
    if (wait) await later(2500);
    return `${first} ${await connect(request)}`;
  } catch (error: any) {
    return error.message;
  } finally {
    server.close();
  }
};

// All at once: one after the other they wait too long.
const columns = Object.keys(kinds).flatMap((kind) => ["TLSv1.2", "TLSv1.3"].map((version) => [kind, version]));
const names = Object.keys(cases);
const table = await Promise.all(
  names.map((name) => Promise.all(columns.map(([kind, version]) => run(kind, version, name)))),
);
names.forEach((name, row) => {
  console.log(name);
  columns.forEach((column, i) => console.log(" ", ...column, table[row][i]));
});
child.stdin.end();
