// An object that inherits from an Agent, at any depth and also from an instance
// of a subclass, is an Agent: its methods and its pool are the inherited ones.
import * as http from "node:http";
import * as https from "node:https";
import * as net from "node:net";

const server = http.createServer((_req, res) => res.end("answered"));
await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
const port = (server.address() as net.AddressInfo).port;

class Custom extends http.Agent {
  createConnection(options: any): any {
    console.log("  createConnection of the subclass");
    return net.connect(options.port, options.host);
  }
}
class Plain extends http.Agent {}
class Secure extends https.Agent {}
const inherit = (object: any): any => Object.create(object);

function ask(label: string, agent: any) {
  return new Promise<void>((resolve) => {
    const done = (outcome: string) => {
      clearTimeout(timer);
      console.log(`${label}: ${outcome}`);
      resolve();
    };
    const timer = setTimeout(done, 5000, "no answer and no error");
    try {
      http
        .get({ host: "127.0.0.1", port, agent }, (res) => {
          res.resume();
          res.on("end", () => setImmediate(done, `status ${res.statusCode}`));
        })
        .on("error", (error: any) => done(`error ${error.message}`));
    } catch (error: any) {
      done(`threw ${error.name}`);
    }
  });
}

await ask("subclass", new Custom());
await ask("inherits from an Agent", inherit(new http.Agent()));
await ask("inherits from a subclass", inherit(new Custom()));
await ask("two levels", inherit(inherit(new Custom())));
await ask("two levels, no hook", inherit(inherit(new Plain())));

// One pool for the Agent and what inherits from it.
{
  const base: any = new Custom({ keepAlive: true, maxSockets: 1 });
  const agent = inherit(inherit(base));
  await Promise.all([ask("first", agent), ask("queued", agent)]);
  await ask("reused", base);
  console.log("free", Object.values(base.freeSockets).map((list: any) => list.length).join());
  base.destroy();
}

// What the constructor never ran on has no pool.
await ask("inherits from the prototype", inherit(http.Agent.prototype));
await ask("inherits from the subclass prototype", inherit(Custom.prototype));

for (const base of [new Plain({ maxSockets: 3 }), new Secure({ keepAlive: true })] as any[]) {
  const agent = inherit(inherit(base));
  console.log(Object.keys(base).join());
  for (const name of ["options", "sockets", "freeSockets", "requests"]) {
    console.log(name, agent[name] === base[name], typeof agent[name], name in agent);
  }
  console.log(agent.maxSockets, agent.maxFreeSockets, agent.maxTotalSockets, agent.keepAlive);
  console.log(agent.protocol, agent.defaultPort, agent.scheduling, agent.maxCachedSessions);
  agent.maxSockets = 7;
  console.log("own", agent.maxSockets, base.maxSockets);
}
server.closeAllConnections();
server.close();
