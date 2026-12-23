// An Agent subclass with its own `createConnection` keeps Node's pool:
// keep-alive reuse, the `maxSockets` queue, and the methods around them.
import * as http from "node:http";
import * as net from "node:net";

const server = http.createServer((_req, res) => {
  setTimeout(() => res.end("ok"), 2);
});
await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
const port = (server.address() as net.AddressInfo).port;

class Counting extends http.Agent {
  opened = 0;
  createConnection(options: any, _callback: any): any {
    this.opened++;
    return net.connect(options.port, options.host);
  }
}

function get(agent: http.Agent, path = "/") {
  return new Promise<string>((resolve) => {
    const req = http.get({ host: "127.0.0.1", port, path, agent }, (res) => {
      res.resume();
      res.on("end", () => {
        setImmediate(() => resolve(`${path} reused ${req.reusedSocket}`));
      });
    });
    req.on("error", (error: any) => resolve(`${path} ${error.message}`));
  });
}

{
  const agent = new Counting({ keepAlive: true, keepAliveMsecs: 5000 });
  for (const path of ["/1", "/2", "/3"]) console.log(await get(agent, path));
  console.log("keep-alive opened:", agent.opened);
  console.log("free:", Object.values(agent.freeSockets).flat().length);
  agent.destroy();
}
{
  const agent = new Counting();
  for (const path of ["/1", "/2"]) console.log(await get(agent, path));
  console.log("no keep-alive opened:", agent.opened);
}
{
  const agent = new Counting({ maxSockets: 1 });
  const all = ["/a", "/b", "/c"].map((path) => get(agent, path));
  console.log("while queued:", agent.opened);
  console.log("queued:", Object.values(agent.requests).flat().length);
  await Promise.all(all);
  console.log("maxSockets opened at least one:", agent.opened >= 1);
  agent.destroy();
}
{
  const agent = new Counting({ keepAlive: true, maxSockets: 1 });
  const all = ["/a", "/b", "/c"].map((path) => get(agent, path));
  for (const line of await Promise.all(all)) console.log(line);
  console.log("maxSockets keep-alive opened:", agent.opened);
  agent.destroy();
}
{
  // A failed connection gives its slot back to the next request.
  let attempt = 0;
  class Flaky extends Counting {
    createConnection(options: any, callback: any): any {
      if (attempt++ === 0) return void callback(new Error("first refused"));
      return super.createConnection(options, callback);
    }
  }
  const agent = new Flaky({ maxSockets: 1 });
  console.log(await get(agent, "/first"));
  console.log(await get(agent, "/second"));
  agent.destroy();
}
{
  class Hooks extends Counting {
    keepSocketAlive(socket: any): any {
      console.log("keepSocketAlive:", socket instanceof net.Socket);
      return super.keepSocketAlive(socket);
    }
    reuseSocket(socket: any, req: any): any {
      console.log("reuseSocket:", req instanceof http.ClientRequest);
      super.reuseSocket(socket, req);
    }
  }
  const agent = new Hooks({ keepAlive: true });
  await get(agent);
  await get(agent);
  console.log("hooks opened:", agent.opened);
  agent.destroy();
  class Never extends Counting {
    keepSocketAlive(): any {
      return false;
    }
  }
  const never = new Never({ keepAlive: true });
  await get(never);
  await get(never);
  console.log("refused reuse opened:", never.opened);
  never.destroy();
}
{
  class Wrapped extends Counting {
    addRequest(req: any, options: any): any {
      console.log("addRequest:", options.path);
      // @ts-ignore
      return super.addRequest(req, options);
    }
    createSocket(req: any, options: any, callback: any): any {
      console.log("createSocket:", typeof options._agentKey);
      // @ts-ignore
      super.createSocket(req, options, (error: any, socket: any) => {
        console.log("created:", error, socket instanceof net.Socket);
        callback(error, socket);
      });
    }
  }
  const agent = new Wrapped();
  console.log(await get(agent, "/wrapped"), agent.opened);
}

server.closeAllConnections();
server.close();
