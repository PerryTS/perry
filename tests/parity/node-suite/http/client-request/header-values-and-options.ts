// What a client request refuses in a header, which options it reads, and what
// its head says.
import http from "node:http";
import net from "node:net";

let seen = "";
const server = net.createServer((socket) => {
  socket.on("error", () => {});
  socket.on("data", (data) => {
    seen += data.toString("latin1");
    if (!seen.endsWith("\r\n\r\n") && !seen.endsWith("body")) return;
    socket.end("HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
  });
});
await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
const { port } = server.address() as net.AddressInfo;
const text = (value: any) => String(JSON.stringify(value)).replaceAll(String(port), "PORT");

async function send(name: string, options: any, change?: (request: any) => void, body?: string) {
  seen = "";
  try {
    const request: any = http.request({ host: "127.0.0.1", port, agent: false, ...options });
    request.on("error", () => {});
    try {
      change?.(request);
    } catch (error) {
      request.destroy();
      throw error;
    }
    await new Promise<void>((done) => {
      request.on("response", (response: any) => response.resume().on("end", done));
      request.end(body);
    });
    console.log(name, text(seen));
  } catch (error: any) {
    console.log(name, error.name, error.code, error.message);
  }
}

const symbol: any = Symbol("s");
await send("symbol", { headers: { "X-A": symbol } });
await send("symbol, flat", { headers: ["X-A", symbol] });
await send("symbol, pairs", { headers: [["X-A", symbol]] });
await send("symbol, setHeader", {}, (request) => request.setHeader("X-A", symbol));
await send("symbol, appendHeader", {}, (request) => request.appendHeader("X-A", symbol));
await send("undefined in a list, flat", { headers: ["X-A", ["a", undefined]] });
await send("undefined in a list, pairs", { headers: [["X-A", ["a", undefined]]] });
await send("symbol in a list, flat", { headers: ["X-A", ["a", symbol]] });
await send("lists, flat", { headers: ["X-A", ["a", 1], "Cookie", ["b", "c"], "X-B", []] });

const chunked = (value: boolean) => (request: any) => (request.useChunkedEncodingByDefault = value);
await send("GET with a length", {}, chunked(true), "body");
await send("GET without a body", {}, chunked(true));
await send("POST without framing", { method: "POST" }, chunked(false), "body");

const headers = new Headers({ "x-z": "1", "a-a": "2" });
headers.append("set-cookie", "b");
headers.append("set-cookie", "c");
await send("setHeaders", {}, (request) => request.setHeaders(headers));
const map = new Map<string, any>([["set-cookie", ["b", "c"]], ["x-z", "1"]]);
await send("setHeaders of a Map", {}, (request) => request.setHeaders(map));

// The options are the own enumerable properties of the argument.
const read: string[] = [];
const own = (value: any, key: string, enumerable: boolean) => ({
  enumerable,
  get() {
    read.push(key);
    return value;
  },
});
const inherited = Object.defineProperties({}, {
  path: own("/inherited", "path", true),
  headers: own({ "X-Inherited": "1" }, "headers", true),
});
const options: any = Object.create(inherited, {
  host: own("127.0.0.1", "host", true),
  port: own(port, "port", true),
  agent: own(false, "agent", true),
  method: own("POST", "method", false),
  auth: own("a:b", "auth", false),
});
for (const url of [undefined, `http://127.0.0.1:${port}/url`]) {
  seen = "";
  read.length = 0;
  await new Promise<void>((done) => {
    const answered = (response: any) => response.resume().on("end", done);
    const request = url ? http.request(url, options, answered) : http.request(options, answered);
    request.end();
  });
  console.log("options", read.join(), text(seen));
}

seen = "";
await new Promise<void>((done) => {
  const request = new (http as any).ClientRequest(new URL(`http://127.0.0.1:${port}/new?x`));
  request.on("response", (response: any) => response.resume().on("end", done));
  request.end();
});
console.log("new ClientRequest(URL)", text(seen.split("\r\n")[0]));

for (const given of [["X-A", "1"], { "X-A": "1" }] as any[]) {
  const request: any = http.request({ host: "127.0.0.1", port, agent: false, headers: given });
  console.log("_header", text(request._header));
  await new Promise<void>((done) => {
    request.on("response", (response: any) => response.resume().on("end", done));
    request.end();
  });
  console.log("_header once sent", text(request._header));
}
server.close();
