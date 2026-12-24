// `once` and the other emitter members of a session and of a stream.
import * as http2 from "node:http2";

const members = ["once", "off", "removeListener", "removeAllListeners", "listenerCount", "prependListener",
  "prependOnceListener", "listeners", "rawListeners", "eventNames", "emit", "setMaxListeners"];
const surface = (name: string, object: any) =>
  log(name, members.filter((member) => typeof object[member] !== "function").join() || "all");

const exercise = (name: string, target: any) => {
  const order: string[] = [];
  const push = (text: string) => (...args: any[]) => order.push(`${text}(${args.join()})`);
  const [a, b, c, d] = ["a", "b", "c", "d"].map(push);
  target.on("custom", a).once("custom", b).prependListener("custom", c).prependOnceListener("custom", d);
  log(name, target.listenerCount("custom"), target.listeners("custom").indexOf(b), target.rawListeners("custom").length);
  log(name, target.emit("custom", 1, 2, 3, 4), order.splice(0).join(" "));
  log(name, target.emit("custom"), order.splice(0).join(" "));
  target.off("custom", a);
  log(name, target.eventNames().includes("custom"), target.listenerCount("custom"));
  target.removeAllListeners("custom");
  log(name, target.eventNames().includes("custom"), target.emit("custom"), target.setMaxListeners(20) === target);
  try { target.emit("error", new Error("unheard")); } catch (error: any) { log(name, error.message); }
};

// Each side has its own order.
const lines: Record<string, string[]> = { client: [], server: [] };
let side = "client";
const log = (...args: any[]) => lines[side].push(args.join(" "));
const on = (name: string, act: (...args: any[]) => void) => (...args: any[]) => { side = name; act(...args); };

const server = http2.createServer();
server.on("session", on("server", (session) => {
  surface("server session", session);
  session.once("close", on("server", () => log("server session close")));
}));
server.on("stream", on("server", (stream) => {
  surface("server stream", stream);
  exercise("server stream", stream);
  stream.respond();
  stream.end("x");
}));
server.listen(0, "127.0.0.1", on("client", () => {
  const client = http2.connect(`http://127.0.0.1:${(server.address() as any).port}`);
  surface("client session", client);
  exercise("client session", client);
  client.once("connect", on("client", () => log("connect")));
  client.once("close", on("client", () => {
    log("client session close");
    server.close(() => console.log(lines.client.join("\n") + "\n" + lines.server.join("\n")));
  }));
  const req = client.request({ ":path": "/" });
  surface("client stream", req);
  exercise("client stream", req);
  req.once("response", on("client", (headers, flags) => log("response", headers[":status"], flags)));
  req.once("data", on("client", (chunk) => log("data", String(chunk))));
  req.once("end", () => client.close());
}));
