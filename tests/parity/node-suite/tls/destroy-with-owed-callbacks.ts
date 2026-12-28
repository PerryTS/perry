import { readFileSync } from "node:fs";
import tls from "node:tls";

// What a TLS socket was given before destroy() and never sent reports the
// destroyed stream, and what left it reports no error.
const key = readFileSync(new URL("./fixtures/localhost-key.pem", import.meta.url));
const cert = readFileSync(new URL("./fixtures/localhost-cert.pem", import.meta.url));
const text = (e: any) => (e == null ? String(e) : `${e.code} ${e.message}`);
const server = tls.createServer({ key, cert }, (s) => {
  s.on("error", () => {});
  s.resume();
});
await new Promise<void>((done) => server.listen(0, "127.0.0.1", () => done()));
const port = (server.address() as any).port;
const cases: [string, (c: tls.TLSSocket, note: (name: string) => (e?: any) => void) => void][] = [
  ["write, destroy", (c, note) => { c.write("a", note("write")); c.destroy(); }],
  ["write, destroy(error)", (c, note) => { c.write("a", note("write")); c.destroy(new Error("mine")); }],
  ["end(cb), destroy", (c, note) => { c.end(note("end")); c.destroy(); }],
  ["destroy, end(cb)", (c, note) => { c.destroy(); c.end(note("end")); }],
  ["destroy, write", (c, note) => { c.destroy(); c.write("x", note("write")); }],
];
for (const [name, run] of cases) {
  const seen: string[] = [];
  const client = tls.connect({ port, host: "127.0.0.1", rejectUnauthorized: false });
  client.on("error", (e) => seen.push(`error ${text(e)}`));
  await new Promise<void>((done) => client.once("secureConnect", () => setTimeout(done, 5)));
  const closed = new Promise<void>((done) => client.once("close", () => { seen.push("close"); done(); }));
  run(client, (label) => (e) => seen.push(`${label} ${text(e)}`));
  seen.push("sync");
  await closed;
  await new Promise((done) => setTimeout(done, 20));
  console.log(name, ":", seen.join(" | "));
}
server.close();
