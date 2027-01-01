// The blockList of a request or its Agent; a server takes only the property.
import http from "node:http";
import net from "node:net";
import { once } from "node:events";

const loopback = new net.BlockList();
loopback.addSubnet("127.0.0.0", 8);
const other = new net.BlockList();
other.addAddress("10.0.0.1");

const server: any = http.createServer({ blockList: loopback } as any, (_request, response) => response.end("hello"));
server.listen(0, "127.0.0.1");
await once(server, "listening");
const port = server.address().port;
let accepted = 0;
server.on("connection", () => accepted++);

const get = (options: any) =>
  new Promise<string>((done) => {
    const request = http.get({ port, host: "127.0.0.1", ...options }, (response) => {
      response.resume();
      response.on("end", () => done(`status ${response.statusCode}`));
    });
    request.on("error", (error: any) => done(`${error.name} ${error.code} ${error.message}`));
  });
async function show(label: string, options: any) {
  const before = accepted;
  console.log(label, await get(options), accepted - before);
}

console.log("server property", Object.hasOwn(server, "blockList"));
await show("no list", { agent: false });
await show("request", { blockList: loopback });
await show("request without agent", { blockList: loopback, agent: false });
await show("request allowed", { blockList: other, agent: false });
await show("name", { blockList: loopback, host: "localhost", family: 4 });
const agent = new http.Agent({ blockList: loopback } as any);
await show("agent", { agent });
await show("agent wins", { agent, blockList: other });
await show("createConnection", {
  blockList: loopback,
  createConnection: (options: any) => net.connect(options),
});
const one = new http.Agent({ maxSockets: 1 });
console.log("queued", (await Promise.all([get({ agent: one }), get({ agent: one, blockList: loopback })])).join(", "));

server.blockList = loopback;
const refused = net.connect(port, "127.0.0.1");
refused.on("error", () => {});
refused.resume();
const before = accepted;
await once(refused, "close");
console.log("server refuses", accepted - before);
server.close();
