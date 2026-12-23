// Every call Node's Agent makes on itself, and every event of the Agent and its
// sockets, in order, for the ways a request can get a connection.
import * as http from "node:http";
import * as net from "node:net";

const log: string[] = [];
const names = new Map<any, string>();
const id = (value: any, kind: string) => {
  if (!value) return String(value);
  if (!names.has(value)) names.set(value, `${kind}${[...names.values()].filter((n) => n.startsWith(kind)).length}`);
  return names.get(value);
};
const options = (o: any) => `{${o?.path ?? o?.port === undefined ? "" : ""}${o?._agentKey ? "key " : ""}${typeof o?.host}}`;
class Traced extends http.Agent {
  getName(o: any): string { return super.getName(o); }
  addRequest(req: any, o: any): void { log.push(`addRequest ${id(req, "req")} ${options(o)}`); (super.addRequest as any)(req, o); }
  createSocket(req: any, o: any, cb: any): void { log.push(`createSocket ${id(req, "req")} ${options(o)} ${typeof cb}`); (super.createSocket as any)(req, o, (err: any, s: any) => { log.push(`created ${id(s, "sock")}`); cb(err, s); }); }
  createConnection(o: any, cb: any): any { log.push(`createConnection ${options(o)} ${typeof cb}`); const s = (super.createConnection as any)(o, cb); watch(s); return s; }
  keepSocketAlive(s: any): any { const r = (super.keepSocketAlive as any)(s); log.push(`keepSocketAlive ${id(s, "sock")} ${r}`); return r; }
  reuseSocket(s: any, req: any): void { log.push(`reuseSocket ${id(s, "sock")} ${id(req, "req")}`); (super.reuseSocket as any)(s, req); }
  removeSocket(s: any, o: any): void { log.push(`removeSocket ${id(s, "sock")} ${options(o)} total ${(this as any).totalSocketCount}`); (super.removeSocket as any)(s, o); }
}
function watch(s: any) {
  s.on("free", () => log.push(`socket free ${id(s, "sock")}`));
  s.on("close", () => log.push(`socket close ${id(s, "sock")}`));
  s.on("agentRemove", () => log.push(`socket agentRemove ${id(s, "sock")}`));
}
const servers = [0, 1].map(() => http.createServer((req, res) => {
  if (req.url === "/close") res.setHeader("Connection", "close");
  if (req.url === "/slow") setTimeout(() => res.end("slow"), 20); else res.end("ok");
}));
for (const s of servers) {
  s.on("upgrade", (_req, socket) => { socket.on("error", () => {}); socket.end("HTTP/1.1 101 Switching Protocols\r\nConnection: Upgrade\r\nUpgrade: x\r\n\r\n"); });
  await new Promise<void>((r) => s.listen(0, "127.0.0.1", r));
}
const port = (n: number) => (servers[n].address() as net.AddressInfo).port;
const get = (agent: any, path = "/", n = 0, more: any = {}) => {
  const req: any = http.get({ host: "127.0.0.1", port: port(n), path, agent, ...more });
  const name = id(req, "req");
  req.on("socket", (s: any) => log.push(`${name} socket ${id(s, "sock")} reused ${req.reusedSocket}`));
  req.on("close", () => log.push(`${name} close`));
  const done = new Promise<void>((r) => {
    req.on("error", (e: any) => { log.push(`${name} error ${e.code ?? e.message}`); r(); });
    req.on("response", (res: any) => { res.resume(); res.on("end", () => { log.push(`${name} end`); setTimeout(r, 30); }); });
  });
  return Object.assign(done, { req });
};
const quiet = (ms = 60) => new Promise((r) => setTimeout(r, ms));
const count = (list: any) => Object.values(list).map((l: any) => l.length).join("+") || "0";
async function scene(label: string, opts: any, run: (agent: any) => Promise<any>) {
  names.clear(); log.length = 0;
  const agent: any = new Traced(opts);
  agent.on("free", (s: any, o: any) => log.push(`agent free ${id(s, "sock")} ${options(o)}`));
  const timer = new Promise((r) => setTimeout(r, 1500, "HANG"));
  const end = await Promise.race([run(agent), timer]);
  await quiet();
  log.push(`now sockets ${count(agent.sockets)} free ${count(agent.freeSockets)} requests ${count(agent.requests)} total ${agent.totalSocketCount}${end === "HANG" ? " HANG" : ""}`);
  console.log(`== ${label}\n${log.join("\n")}`);
  agent.destroy();
  await quiet();
}
await scene("no keepAlive", {}, async (a) => { await get(a); });
await scene("keepAlive", { keepAlive: true }, async (a) => { await get(a); await get(a); });
await scene("keepAlive, server closes", { keepAlive: true }, async (a) => { await get(a, "/close"); });
await scene("queue, keepAlive", { keepAlive: true, maxSockets: 1 }, async (a) => { await Promise.all([get(a), get(a)]); });
await scene("queue, no keepAlive", { maxSockets: 1 }, async (a) => { await Promise.all([get(a), get(a)]); });
await scene("queue, server closes", { keepAlive: true, maxSockets: 1 }, async (a) => { await Promise.all([get(a, "/close"), get(a)]); });
await scene("other origin", { keepAlive: true, maxTotalSockets: 1 }, async (a) => { await Promise.all([get(a, "/close"), get(a, "/", 1)]); });
await scene("maxFreeSockets", { keepAlive: true, maxFreeSockets: 1 }, async (a) => { await Promise.all([get(a), get(a, "/slow")]); });
await scene("upgrade", { keepAlive: true, maxSockets: 1 }, async (a) => {
  const first = get(a, "/", 0, { headers: { Connection: "Upgrade", Upgrade: "x" } });
  const up = new Promise<void>((r) => first.req.on("upgrade", (_res: any, s: any) => { log.push("upgrade"); s.resume(); s.on("error", () => {}); setTimeout(r, 30); }));
  await Promise.all([up, get(a)]);
});
await scene("destroyed while queued", { keepAlive: true, maxSockets: 1 }, async (a) => {
  const first = get(a, "/slow"); const second = get(a); const third = get(a);
  second.req.destroy();
  await Promise.all([first, third]);
});
await scene("destroyed while running", { keepAlive: true, maxSockets: 1 }, async (a) => {
  const first = get(a, "/slow"); const second = get(a);
  first.req.on("socket", (s: any) => s.once("connect", () => first.req.destroy()));
  await second;
});
await scene("socket destroyed with an error", { keepAlive: true, maxSockets: 1 }, async (a) => {
  const first = get(a, "/slow");
  first.req.on("socket", (s: any) => s.destroy(new Error("mine")));
  await first; await get(a);
});
for (const s of servers) { s.closeAllConnections(); s.close(); }
