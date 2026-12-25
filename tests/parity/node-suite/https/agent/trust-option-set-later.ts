// parity-node-argv: --no-warnings
// `agent.options.rejectUnauthorized` counts as it is when the request is made.
import * as fs from "node:fs";
import * as https from "node:https";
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

const get = (agent: https.Agent | undefined, own: any = {}) =>
  new Promise<string>((done) => {
    const request = https.get({ host: "127.0.0.1", servername: "localhost", port, agent, ...own }, (response) => {
      response.resume();
      response.on("end", () => setTimeout(done, 10, `accepted, reused ${request.reusedSocket}`));
    });
    request.on("error", (error: any) => done(`refused ${error.code}`));
  });

const agent: any = new https.Agent({ keepAlive: true });
console.log("as made", await get(agent));
agent.options.rejectUnauthorized = true;
console.log("true", await get(agent), "|", await get(agent, { rejectUnauthorized: false }));
agent.options.rejectUnauthorized = false;
console.log("false", await get(agent), "|", await get(agent, { rejectUnauthorized: true }));
agent.destroy();
const plain: any = new https.Agent({ rejectUnauthorized: false });
plain.options.rejectUnauthorized = undefined;
console.log("undefined", await get(plain), "|", await get(plain, { rejectUnauthorized: false }));
delete plain.options.rejectUnauthorized;
console.log("deleted", await get(plain), "|", await get(plain, { rejectUnauthorized: true }));
plain.options = { ...plain.options, rejectUnauthorized: true };
console.log("replaced", await get(plain));

const strict: any = new https.Agent({ rejectUnauthorized: true });
console.log("strict", await get(strict));
strict.options.rejectUnauthorized = false;
console.log("strict made loose", await get(strict));

class Own extends https.Agent {}
const own: any = new Own();
own.options.rejectUnauthorized = true;
console.log("subclass", await get(own));

const shared: any = https.globalAgent;
console.log("global", await get(undefined));
shared.options.rejectUnauthorized = true;
console.log("global true", await get(undefined));
process.exit(0);
