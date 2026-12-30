import { readFileSync } from "node:fs";
import tls from "node:tls";

// A context that the program wrote to is still the one that was made: what it
// serves cannot become the certificate of another one.

const read = (name: string) => readFileSync(new URL(`../fixtures/${name}.pem`, import.meta.url));
const key = read("localhost-key");
const first: any = tls.createSecureContext({ key, cert: read("api-local-cert") });
const second: any = tls.createSecureContext({ key, cert: read("localhost-cert") });
const server = tls.createServer({
  key, cert: read("localhost-cert"),
  SNICallback: (name, answer) => answer(null, name === "first.test" ? first : second),
});
await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
const served = (servername: string) => new Promise<string>((done) => {
  const client = tls.connect({
    host: "127.0.0.1", port: (server.address() as any).port, servername, rejectUnauthorized: false,
  }, () => {
    done(String((client.getPeerCertificate() as any).subject?.CN));
    client.destroy();
  });
});
console.log(await served("first.test"));
const id = { value: first.context.contextId };
const changes = [
  () => { second.context.contextId = id.value; },
  () => Object.defineProperty(second.context, "contextId", id),
  () => delete second.context.contextId,
];
for (const change of changes) {
  try { change(); } catch {}
  console.log(await served("second.test"), await served("first.test"));
}
server.close();
