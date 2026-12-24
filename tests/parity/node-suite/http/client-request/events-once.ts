// `events.once` takes a client request, its response and an Agent.
import { once } from "node:events";
import http from "node:http";

const server = http.createServer((request, response) => {
  if (request.url !== "/hang") response.end("hello");
});
await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
const base = { host: "127.0.0.1", port: (server.address() as any).port, agent: false as any };

const request = http.get(base);
const [response] = await once(request, "response");
console.log("response", response.statusCode);
response.resume();
await once(response, "end");
console.log("end");

try {
  await once(http.get({ host: "127.0.0.1", port: 1 }), "response");
} catch (error: any) {
  console.log("rejected", error.code);
}

const hung = http.get({ ...base, path: "/hang" });
hung.on("error", () => {});
const controller = new AbortController();
const waiting = once(hung, "response", { signal: controller.signal });
controller.abort();
await waiting.catch((error) => console.log(error.name));
console.log(hung.listenerCount("response"), hung.listenerCount("error"));
hung.destroy();

const agent = new http.Agent({ keepAlive: true });
const free = once(agent, "free");
http.get({ ...base, agent }, (r) => r.resume());
await free;
console.log("free");
agent.destroy();
for (const value of [{}, 1] as any[])
  await once(value, "x").catch((error) => console.log(error.code, error.message));
server.close();
