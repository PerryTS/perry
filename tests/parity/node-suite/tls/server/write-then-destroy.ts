// What an accepted socket wrote is not lost when it is destroyed in a later turn.
import * as fs from "node:fs";
import * as tls from "node:tls";
import { once } from "node:events";
import { join } from "node:path";

const fixtures = join(import.meta.dirname, "../fixtures");
const cert = fs.readFileSync(join(fixtures, "localhost-cert.pem"));
const key = fs.readFileSync(join(fixtures, "localhost-key.pem"));

const cases: [string, (socket: any) => void][] = [
  ["write", (s) => { s.write("hello"); setImmediate(() => s.destroy()); }],
  ["three writes", (s) => { s.write("one,"); s.write("two,"); s.write("three"); setImmediate(() => s.destroy()); }],
  ["end", (s) => { s.end("hello"); setImmediate(() => s.destroy()); }],
  ["destroy(error)", (s) => { s.write("hello"); setImmediate(() => s.destroy(new Error("mine"))); }],
];
for (const [name, act] of cases) {
  const server = tls.createServer({ cert, key }, (s) => { s.on("error", () => {}); act(s); });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  const seen = new Map<string, number>();
  for (let i = 0; i < 25; i++) {
    const client = tls.connect({ port: (server.address() as any).port, host: "127.0.0.1", rejectUnauthorized: false });
    let text = "";
    client.on("data", (d) => { text += d; }).on("error", () => {});
    await new Promise((done) => client.on("close", done));
    seen.set(text, (seen.get(text) ?? 0) + 1);
  }
  console.log(name, [...seen]);
  server.close();
}
