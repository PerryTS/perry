import * as http from "node:http";
import { EventEmitter } from "node:events";

// An Agent nobody changed is served without building its lists or emitting its
// events. Whatever the program then reads or replaces has to show all of it.

const server = http.createServer((req, res) => res.end(req.url));
const shape = (list: any) =>
  Object.keys(list).map((key) => [key.replace(/\d{4,}/, "PORT"), list[key].length]);
const lists = (agent: any) =>
  JSON.stringify([shape(agent.sockets), shape(agent.freeSockets), shape(agent.requests), agent.totalSocketCount]);

function get(agent: http.Agent, path: string): Promise<string> {
  return new Promise((resolve, reject) => {
    const { port } = server.address() as any;
    http.get({ host: "127.0.0.1", port, path, agent }, (res) => {
      let body = "";
      res.on("data", (chunk) => (body += chunk));
      res.on("end", () => resolve(body));
    }).on("error", reject);
  });
}
const turn = () => new Promise((resolve) => setTimeout(resolve, 20));
const single = () => new http.Agent({ keepAlive: true, maxSockets: 1 });

async function burst(agent: http.Agent, name: string) {
  console.log(name, (await Promise.all([1, 2, 3].map((n) => get(agent, `/${name}${n}`)))).join());
  await turn();
}

async function main() {
  // The lists read while requests wait, and again when they are over.
  const read = single();
  const waiting = [1, 2, 3].map((n) => get(read, `/read${n}`));
  console.log("waiting", lists(read));
  console.log(read.requests === read.requests, Array.isArray(Object.values(read.requests)[0]));
  console.log((await Promise.all(waiting)).join());
  await turn();
  console.log("idle", lists(read));

  // A socket parked before the first read is the one the list shows.
  const parked = single();
  await burst(parked, "parked");
  const [free] = Object.values(parked.freeSockets)[0]!;
  let reused = false;
  const req = http.get({ host: "127.0.0.1", port: (server.address() as any).port, agent: parked });
  req.on("socket", (socket) => (reused = socket === (free as any)));
  await new Promise((resolve) => req.on("response", (res) => res.resume().on("end", resolve)));
  await turn();
  console.log("same socket", reused, req.reusedSocket, lists(parked));

  // A request taken out of the queue never runs.
  const edited = single();
  const kept = [get(edited, "/kept1"), get(edited, "/kept2")];
  let dropped = "no answer";
  get(edited, "/dropped").then((body) => (dropped = body));
  Object.values(edited.requests)[0]!.pop();
  console.log((await Promise.all(kept)).join());
  await turn();
  console.log("dropped", dropped, lists(edited));

  // Methods replaced between requests, on the Agent and on its prototype.
  const changed: any = single();
  await burst(changed, "before");
  const calls: string[] = [];
  for (const name of ["addRequest", "reuseSocket", "keepSocketAlive", "removeSocket", "getName", "emit"]) {
    const original = changed[name];
    changed[name] = function (...args: any[]) {
      calls.push(name === "emit" ? `emit ${args[0]}` : name);
      return original.apply(this, args);
    };
  }
  await burst(changed, "after");
  console.log([...new Set(calls)].sort().join());
  const count = calls.length;
  for (const name of ["addRequest", "reuseSocket", "keepSocketAlive", "removeSocket", "getName", "emit"]) {
    delete changed[name];
  }
  await burst(changed, "restored");
  console.log("calls stopped", calls.length === count);

  const proto: any = http.Agent.prototype;
  const { keepSocketAlive } = proto;
  let kept2 = 0;
  proto.keepSocketAlive = function (socket: any) {
    kept2++;
    return keepSocketAlive.call(this, socket);
  };
  await burst(changed, "prototype");
  proto.keepSocketAlive = keepSocketAlive;
  await burst(changed, "own");
  console.log("prototype calls", kept2);

  // Listeners and an `emit` that see a socket become free.
  const heard: any = single();
  let agentFree = 0;
  let socketFree = 0;
  await burst(heard, "unheard");
  heard.on("free", () => agentFree++);
  await burst(heard, "heard");
  const socket: any = Object.values(heard.freeSockets as Record<string, any[]>)[0]![0];
  socket.on("free", () => socketFree++);
  await burst(heard, "socket");
  console.log("free", agentFree, socketFree);

  const patched = single();
  await burst(patched, "unpatched");
  const { emit } = EventEmitter.prototype;
  const seen: string[] = [];
  EventEmitter.prototype.emit = function (this: any, event: any, ...args: any[]) {
    if (event === "free") seen.push(this === patched ? "agent" : "socket");
    return emit.call(this, event, ...args);
  };
  await burst(patched, "patched");
  EventEmitter.prototype.emit = emit;
  console.log(seen.join());

  // What the options say after the request does not reach a queued one.
  const queued = single();
  const first = get(queued, "/first");
  const options = { host: "127.0.0.1", port: (server.address() as any).port, path: "/second", agent: queued };
  const second = new Promise((resolve) =>
    http.get(options, (res) => res.on("data", (chunk) => resolve(String(chunk)))),
  );
  options.path = "/other";
  options.port = 1;
  console.log(await first, await second);

  for (const agent of [read, parked, edited, changed, heard, patched, queued]) agent.destroy();
  await turn();
  console.log("destroyed", lists(changed), lists(queued));
  server.close();
}

server.listen(0, "127.0.0.1", main);
