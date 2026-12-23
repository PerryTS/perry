// A request on a kept socket that the server closes fails and is not sent
// again; a socket whose response was not read is not free.
import * as http from "node:http";
import * as net from "node:net";

const log: string[] = [];
const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));

class OwnConnect extends http.Agent {
  createConnection(o: any, cb: any): any {
    log.push("create");
    return (super.createConnection as any)(o, cb);
  }
  removeSocket(s: any, o: any): void {
    log.push("remove");
    (super.removeSocket as any)(s, o);
  }
  reuseSocket(s: any, r: any): void {
    log.push("reuse");
    (super.reuseSocket as any)(s, r);
  }
}
class OwnRemove extends http.Agent {
  removeSocket(s: any, o: any): void {
    log.push("remove");
    (super.removeSocket as any)(s, o);
  }
}

let connections = 0;
// Answers the first request of a connection and drops it at the second.
const server = net.createServer((s) => {
  connections++;
  let requests = 0;
  s.on("error", () => {});
  s.on("data", () => {
    if (++requests === 2) return void s.destroy();
    s.write("HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok");
  });
});
await new Promise<void>((r) => server.listen(0, "127.0.0.1", r));
const port = (server.address() as any).port;

const get = (agent: any, read = true) =>
  new Promise<string>((done) => {
    const req: any = http.get({ host: "127.0.0.1", port, agent }, (res) => {
      if (!read) return done("unread");
      res.resume();
      res.on("end", () => setTimeout(done, 30, `ok ${req.reusedSocket}`));
    });
    req.on("error", (e: any) => {
      log.push(`error ${e.code}`);
      setTimeout(done, 30, "error");
    });
    req.on("close", () => log.push("request close"));
  });
const count = (lists: any) => Object.keys(lists).length;

const agents: [string, any][] = [
  ["own createConnection", new OwnConnect({ keepAlive: true })],
  ["own removeSocket", new OwnRemove({ keepAlive: true })],
];
for (const [name, agent] of agents) {
  log.length = 0;
  connections = 0;
  console.log(name, await get(agent), await get(agent), "connections", connections);
  console.log(log.join(", "));
  console.log(count(agent.sockets), count(agent.freeSockets), agent.totalSocketCount);
  agent.destroy();
  await wait(20);
}

log.length = 0;
const unread = new OwnRemove({ keepAlive: true, maxSockets: 1 });
console.log(await get(unread, false));
await wait(50);
console.log(count(unread.sockets), count(unread.freeSockets), log.join(", "));
unread.destroy();
await wait(30);
console.log(log.join(", "));
server.close();
