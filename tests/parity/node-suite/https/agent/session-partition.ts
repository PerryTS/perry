import { readFileSync } from "node:fs";
import * as https from "node:https";

// A TLS session is resumed only by the Agent that made it, for the same server
// name, port and TLS options.
const fixture = (name: string) => readFileSync(`tests/parity/node-suite/tls/fixtures/${name}`);
const key = fixture("localhost-key.pem");
const cert = fixture("localhost-cert.pem");
const start = () =>
  new Promise<https.Server>((resolve) => {
    const server = https.createServer({ key, cert }, (req, res) => {
      res.end(String((req.socket as any).isSessionReused()));
    });
    server.listen(0, "127.0.0.1", () => resolve(server));
  });

const main = await start();
const other = await start();
const trusted = { ca: cert, servername: "localhost" };

async function run(label: string, agent: any, ...requests: any[]) {
  const seen: string[] = [];
  for (const options of requests) {
    seen.push(
      await new Promise<string>((resolve) => {
        const port = (main.address() as any).port;
        const req = https.get({ agent, host: "127.0.0.1", port, ...options }, (res) => {
          let body = "";
          res.setEncoding("utf8");
          res.on("data", (chunk) => body += chunk);
          res.on("end", () => resolve(body));
        });
        req.on("error", (error: any) => resolve(error.code));
      }),
    );
  }
  console.log(label, seen.join(" "));
}

class Sub extends https.Agent {}
const loose = { rejectUnauthorized: false };
const first = new https.Agent();
await run("same agent:", first, trusted, trusted);
await run("another agent:", new https.Agent(), trusted);
await run("no agent:", false, trusted, trusted);
await run("subclass:", new Sub(), trusted, trusted);
await run("another subclass instance:", new Sub(), trusted);
await run("subclass options:", new Sub(trusted), {}, {});

await run("server names:", new https.Agent(loose), { servername: "a.test" }, { servername: "b.test" }, { servername: "a.test" });
await run("unverified, then verified:", new https.Agent(), { ...loose, servername: "localhost" }, { servername: "localhost" }, trusted, trusted);
await run("ca, then none:", new https.Agent(), trusted, { servername: "localhost" });
await run("ciphers:", new https.Agent(), trusted, { ...trusted, ciphers: "TLS_AES_256_GCM_SHA384" });
await run("client certificate:", new https.Agent(), trusted, { ...trusted, key, cert }, trusted);
await run("ports:", new https.Agent(), trusted, { ...trusted, port: (other.address() as any).port }, trusted);

const refuse = { checkServerIdentity: () => Object.assign(new Error("refused"), { code: "REFUSED" }) };
await run("own identity check:", new https.Agent(), trusted, { ...trusted, ...refuse, ca: [cert] });
await run("evicted:", new https.Agent({ maxCachedSessions: 1 }), trusted, { ...loose, servername: "a.test" }, trusted);

const written: any = new Sub();
written.maxCachedSessions = 0;
await run("subclass, written limit 0:", written, trusted, trusted);
const shared: any = https.globalAgent;
await run("global agent:", undefined, trusted, trusted);
shared.maxCachedSessions = 0;
await run("global agent, limit 0:", undefined, { ...loose, servername: "a.test" }, { ...loose, servername: "a.test" });
main.close();
other.close();
