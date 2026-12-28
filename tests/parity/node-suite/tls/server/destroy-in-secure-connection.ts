// What a `'secureConnection'` listener writes leaves after the listener, so a
// `destroy()` in it drops the data and the client always hears `'close'`.
import * as fs from "node:fs";
import * as tls from "node:tls";
import { once } from "node:events";
import { join } from "node:path";

const fixtures = join(import.meta.dirname, "../fixtures");
const cert = fs.readFileSync(join(fixtures, "localhost-cert.pem"));
const key = fs.readFileSync(join(fixtures, "localhost-key.pem"));
const big = Buffer.alloc(3_000_000, "x");

const cases: [string, (socket: any) => void][] = [
  ["write, destroy", (s) => { s.write(big); s.destroy(); }],
  ["write, end, destroy", (s) => { s.write(big); s.end(); s.destroy(); }],
  ["two writes, end", (s) => { s.write("one,"); s.write("two,"); s.end("three"); }],
];
for (const [name, act] of cases) {
  const server = tls.createServer({ cert, key }, (s) => { s.on("error", () => {}); s.resume(); act(s); });
  await once(server.listen(0, "127.0.0.1"), "listening");
  const seen = new Set<string>();
  for (let i = 0; i < 20; i++) {
    const client = tls.connect({ port: (server.address() as any).port, host: "127.0.0.1", rejectUnauthorized: false });
    client.on("secureConnect", () => client.write("ask"));
    let text = "";
    client.on("data", (d) => { text += d; }).on("error", () => {});
    await new Promise((done) => client.on("close", done));
    seen.add(text);
  }
  console.log(name, [...seen]);
  server.close();
}
