// No name or value of a request header can start another line of the head.
import http from "node:http";
import https from "node:https";
import net from "node:net";

const raw = net.createServer((socket) => {
  socket.on("error", () => {});
  socket.once("data", (data) => {
    const lines = String(data).split("\r\n").filter((line) => /^x-/i.test(line)).sort();
    console.log("  sent", JSON.stringify(lines));
    socket.end("HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n");
  });
});
await new Promise<void>((done) => raw.listen(0, "127.0.0.1", done));
const base = { host: "127.0.0.1", port: (raw.address() as any).port, agent: false as const };
const bad = "a\r\nX-Injected: 1";
const badName = "X-A: 1\r\nX-B";

const send = (name: string, make: () => any) =>
  new Promise<void>((done) => {
    const end = (...text: any[]) => (console.log(name, ...text), done());
    try {
      const request = make();
      request.on("response", (response: any) => response.resume().on("end", () => end("answered")));
      request.on("connect", () => end("connected"));
      request.on("error", (error: any) => end("error", error.code));
      request.end();
    } catch (error: any) {
      end(error.name, error.code, JSON.stringify(error.message));
    }
  });
const withHeaders = (headers: any) => () => http.request({ ...base, headers });
const later = (change: (request: any) => void) => () => {
  const request = http.request(base);
  request.on("error", () => {});
  try {
    change(request);
  } catch (error) {
    request.destroy();
    throw error;
  }
  return request;
};

await send("value", withHeaders({ "X-A": bad }));
await send("name", withHeaders({ [badName]: "1" }));
await send("Host", withHeaders({ Host: bad }));
await send("list", withHeaders({ "X-A": ["ok", bad] }));
await send("Cookie list", withHeaders({ Cookie: ["ok", bad] }));
await send("above U+00FF", withHeaders({ "X-A": "\u20ac" }));
await send("NUL", withHeaders({ "X-A": "a\0b" }));
await send("DEL", withHeaders({ "X-A": "a\x7fb" }));
await send("tab", withHeaders({ "X-A": "a\tb" }));
await send("number", withHeaders({ "X-A": 5 }));
await send("null", withHeaders({ "X-B": null }));
await send("flat array value", withHeaders(["X-A", bad]));
await send("flat array name", withHeaders([badName, "1"]));
await send("flat array", withHeaders(["X-A", "1", "X-B", "2"]));
await send("odd array", withHeaders(["X-A", "1", "X-B"]));
await send("pair value", withHeaders([["X-A", bad]]));
await send("pair name", withHeaders([[badName, "1"]]));
await send("host option", () => http.request({ ...base, host: `127.0.0.1\r\nX-Injected: 1` }));
await send("with a URL", () => http.request(`http://127.0.0.1:${base.port}`, { agent: false, headers: { "X-A": bad } }));
await send("get", () => http.get({ ...base, headers: { "X-A": bad } }));
await send("CONNECT", () => http.request({ ...base, method: "CONNECT", path: "a:1", headers: { "X-A": bad } }));
await send("https", () => https.request({ ...base, headers: { "X-A": bad } }));
await send("https array", () => https.request({ ...base, headers: ["X-A", bad] as any }));
await send("setHeader value", later((request) => request.setHeader("X-A", bad)));
await send("setHeader name", later((request) => request.setHeader(badName, "1")));
await send("setHeader list", later((request) => request.setHeader("X-A", ["1", bad])));
await send("setHeader undefined", later((request) => request.setHeader("X-A", undefined)));
await send("setHeader", later((request) => request.setHeader("X-A", "1")));
raw.close();
