// An Agent keeps what the program assigns to it, also a value that is no limit
// and a property whose value is `undefined`; a bad `agent` says what it got.
import http from "node:http";

const agent: any = new http.Agent();
for (const name of ["maxSockets", "maxTotalSockets", "maxFreeSockets", "keepAliveMsecs"]) {
  const seen: any[] = [];
  for (const value of [null, "7", undefined, 3, true, Infinity]) seen.push(((agent[name] = value), agent[name]));
  const object = { a: 1 };
  agent[name] = object;
  console.log(name, seen, agent[name] === object);
}
agent.unset = undefined;
agent.set = 1;
console.log("unset" in agent, "set" in agent, "absent" in agent, "getName" in agent, Reflect.has(agent, "unset"));
delete agent.unset;
console.log("unset" in agent);

class Other {}
for (const value of [{}, 5, "x", () => 1, null, true, Symbol("s"), [1], new Other()] as any[])
  try {
    http.get({ agent: value, port: 1, host: "127.0.0.1" }).on("error", () => {});
    console.log("accepted");
  } catch (error: any) {
    console.log(error.code, error.message);
  }

const server = http.createServer((_request, response) => setTimeout(() => response.end("ok"), 10));
await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
const { port } = server.address() as any;
for (const limit of ["1", 1, null, undefined, "x"]) {
  const pool: any = new http.Agent({ keepAlive: true });
  pool.maxSockets = limit;
  const get = () =>
    new Promise<void>((done) => http.get({ port, host: "127.0.0.1", agent: pool }, (r) => r.on("end", () => done()).resume()));
  const both = limit === "1" || limit === 1 ? [get(), get()] : [];
  if (limit === null) http.get({ port, host: "127.0.0.1", agent: pool }).on("error", () => {});
  const count = (list: any) => Object.values(list).flat().length;
  console.log(String(limit), count(pool.sockets), count(pool.requests));
  await Promise.all(both);
  pool.destroy();
}
server.close();
process.exit(0);
