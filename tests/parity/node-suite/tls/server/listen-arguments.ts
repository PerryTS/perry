// Every form of listen(): what it binds, what it refuses, and how it closes.
import * as fs from "node:fs";
import * as net from "node:net";
import * as tls from "node:tls";
import { tmpdir } from "node:os";
import { join } from "node:path";

const fixtures = join(import.meta.dirname, "../fixtures");
const cert = fs.readFileSync(join(fixtures, "localhost-cert.pem"));
const key = fs.readFileSync(join(fixtures, "localhost-key.pem"));
const make = (): any => tls.createServer({ cert, key });
const socketPath = process.platform === "win32"
  ? `\\\\.\\pipe\\tls-listen-${process.pid}`
  : join(tmpdir(), `tls-listen-${process.pid}.sock`);
const missing = join(tmpdir(), "no-such-directory", "s.sock");

const probe = net.createServer();
await new Promise<void>((done) => probe.listen(0, "127.0.0.1", () => done()));
const busy = (probe.address() as net.AddressInfo).port;
const other = net.createServer();
await new Promise<void>((done) => other.listen(0, () => done()));
const free = (other.address() as net.AddressInfo).port;
await new Promise<void>((done) => other.close(() => done()));

const text = (value: unknown) => String(value).replaceAll(socketPath, "PATH").replaceAll(missing, "MISSING")
  .replaceAll(String(busy), "BUSY").replaceAll(String(free), "FREE");
const where = (a: any) => a === null || typeof a === "string" ? text(a) : `${a.address} ${a.family} ${a.port === free ? "FREE" : a.port > 0}`;

const cases: [string, any[], ((server: any) => void)?][] = [
  ["port, host", [free, "127.0.0.1"]],
  ["port, host, backlog, callback", [free, "127.0.0.1", 9, () => console.log("  callback")]],
  ["options", [{ port: free, host: "127.0.0.1" }]],
  ["options, callback", [{ port: free, host: "127.0.0.1", backlog: 5, exclusive: true }, () => console.log("  callback")]],
  ["IPv6 host", [{ port: free, host: "::1", ipv6Only: true }]],
  ["empty host", [{ port: free, host: "" }]],
  ["a host that is no string", [{ port: 0, host: 5 }]],
  ["numeric strings", [{ port: String(free), host: "127.0.0.1" }]],
  ["zero", [0]], ["nothing", []], ["null", [null]], ["undefined", [undefined]],
  ["path", [socketPath, () => console.log("  callback")]],
  ["path option", [{ path: socketPath }]],
  ["busy", [busy, "127.0.0.1", () => console.log("  never")]],
  ["busy options", [{ port: busy, host: "127.0.0.1" }]],
  ["missing directory", [missing]],
  ["no port or path", [{}]],
  ["bad ports", [{ port: 70000 }]], ["negative", [-1]], ["not a number", [{ port: "x" }]],
  ["twice", [0, "127.0.0.1"], (server) => {
    try { server.listen(0); } catch (e: any) { console.log("  second", e.code); }
    server.close();
  }],
  ["bad signal", [{ port: 0, signal: 1 }]],
  ["aborted signal", [{ port: 0, host: "127.0.0.1", signal: AbortSignal.abort() }]],
];
for (const [name, args, listening = (server: any) => server.close()] of cases) {
  console.log(name);
  await new Promise<void>((done) => {
    const server = make();
    server.on("error", (e: any) => { console.log("  error", e.code, e.syscall, text(e.address), text(e.port), text(e.message), server.listening); done(); });
    server.on("listening", () => { console.log("  listening", where(server.address())); listening(server); });
    server.on("close", () => { console.log("  closed", server.listening, fs.existsSync(socketPath)); done(); });
    try { if (server.listen(...args) !== server) console.log("  not chained"); }
    catch (e: any) { console.log("  throws", e.name, e.code, text(e.message)); done(); }
  });
}

const abort = new AbortController();
const server = make();
server.listen({ port: 0, host: "127.0.0.1", signal: abort.signal }, () => abort.abort());
await new Promise((done) => server.on("close", done));
console.log("aborted later");

const local = make();
await new Promise<void>((done) => local.listen(socketPath, () => done()));
const client = net.connect(socketPath, () => { console.log("connected over the path"); client.destroy(); });
await new Promise((done) => client.on("close", done));
await new Promise((done) => local.close(done));
// A failed listen() leaves its callback and its signal to the next one.
const retry = make();
const old = new AbortController();
const heard: string[] = [];
const refused = new Promise((done) => retry.once("error", done));
retry.listen({ port: busy, host: "127.0.0.1", signal: old.signal }, () => heard.push("first"));
await refused;
await new Promise<void>((done) => retry.listen(0, "127.0.0.1", () => { heard.push("second"); done(); }));
console.log("after a failure", heard.join());
const retired = new Promise((done) => retry.on("close", done));
old.abort();
await retired;
console.log("closed by the old signal");

const atOnce = make();
const now = new AbortController();
atOnce.on("listening", () => console.log("never"));
const gone = new Promise((done) => atOnce.on("close", done));
atOnce.listen({ port: 0, host: "127.0.0.1", signal: now.signal });
now.abort();
await gone;
console.log("aborted before listening");

const twice = make();
let inner = true;
const options = {
  host: "127.0.0.1",
  get port() { if (inner) { inner = false; twice.listen(0, "127.0.0.1"); } return 0; },
};
await new Promise<void>((done) => { twice.once("listening", () => done()); twice.listen(options); });
console.log("a getter that listens", where(twice.address()));
await new Promise((done) => twice.close(done));

const odd = `${socketPath}\t\u0001"`;
const named = make();
await new Promise<void>((done) => named.listen(odd, () => done()));
console.log("a path with a tab", named.address() === odd);
await new Promise((done) => named.close(done));
console.log(fs.existsSync(odd));
probe.close();
