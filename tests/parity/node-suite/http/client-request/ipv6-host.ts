// `host` and `hostname` take an IPv6 address, which only the URL and the Host
// header write in brackets.
import http from "node:http";

const server = http.createServer((q, r) => r.end(`${q.headers.host} ${q.url}`));
await new Promise<void>((done) => server.listen(0, "::1", done));
const { port } = server.address() as any;
const agent = new http.Agent({ keepAlive: true });
const send = (name: string, ...args: any[]) =>
  new Promise<void>((done) => {
    const request = (http.get as any)(...args, (response: any) => {
      let text = "";
      response.on("data", (chunk: any) => (text += chunk));
      response.on("end", () => (console.log(name, text.replace(port, "PORT"), request.host), done()));
    });
    request.on("error", (error: any) => (console.log(name, error.code, error.message), done()));
  });
await send("host", { host: "::1", port, agent: false });
await send("hostname", { hostname: "::1", port, path: "/p?q=1" });
await send("both", { hostname: "::1", host: "nowhere.invalid", port });
await send("URL text", `http://[::1]:${port}/u`);
await send("URL", new URL(`http://[::1]:${port}/u`));
await send("own Host", { host: "::1", port, headers: { Host: "x" } });
await send("Agent", { host: "::1", port, agent });
await send("Agent again", { host: "::1", port, agent });
await send("refused", { host: "::1", port: 1, agent: false });
agent.destroy();
server.closeAllConnections();
server.close();
