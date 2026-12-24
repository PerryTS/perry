// An Agent's `keepAlive` applies when it is set after construction.
import http from "node:http";

const server = http.createServer((request, response) => {
  response.end(String(request.headers.connection));
});
await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
const { port } = server.address() as any;

const connectionHeader = (agent: any) =>
  new Promise<string>((done, fail) => {
    http
      .get({ host: "127.0.0.1", port, agent }, (response) => {
        let text = "";
        response.on("data", (chunk) => (text += chunk));
        response.on("end", () => done(text));
      })
      .on("error", fail);
  });

const untyped: any = new http.Agent();
const typed = new http.Agent() as http.Agent & { keepAlive: boolean };
console.log("at first", untyped.keepAlive, await connectionHeader(untyped));
for (const value of [true, false, 1, 0, "yes", ""] as any[]) {
  untyped.keepAlive = value;
  typed.keepAlive = value;
  console.log(
    JSON.stringify(value),
    Boolean(untyped.keepAlive),
    await connectionHeader(untyped),
    Boolean(typed.keepAlive),
    await connectionHeader(typed),
  );
}
const off: any = new http.Agent({ keepAlive: true });
off.keepAlive = false;
console.log("switched off", off.keepAlive, await connectionHeader(off));

for (const agent of [untyped, typed, off]) agent.destroy();
server.close();
