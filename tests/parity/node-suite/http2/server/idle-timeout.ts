// `setTimeout` of a server and of a session ends an idle session.
import * as http2 from "node:http2";

type Case = [string, (server: any) => void];
const cases: Case[] = [
  ["none listens", (s) => console.log(s.timeout, s.setTimeout(100) === s, s.timeout)],
  ["callback", (s) => s.setTimeout(100, (x: any) => { console.log("callback", x.type); x.destroy(); })],
  ["listener", (s) => { s.setTimeout(100); s.on("timeout", (x: any) => { console.log("listener", x.destroyed); x.close(); }); }],
  ["session", (s) => s.on("session", (x: any) => x.setTimeout(100, () => { console.log("session"); x.close(); }))],
  ["session turns it off", (s) => {
    s.setTimeout(100);
    s.on("session", (x: any) => { x.setTimeout(0); setTimeout(() => { console.log("open", !x.destroyed); x.close(); }, 400); });
  }],
];

function next(): void {
  const one = cases.shift();
  if (!one) return;
  const server = http2.createServer((_, res) => res.end("x"));
  one[1](server);
  let answered = false;
  server.on("session", (session) => session.on("close", () => {
    console.log(one[0], "closed", answered);
    server.close(next);
  }));
  server.listen(0, () => {
    const client = http2.connect(`http://localhost:${(server.address() as any).port}`);
    client.on("error", (e: any) => console.log("client", e.code));
    const req = client.request();
    req.resume();
    req.on("close", () => { answered = true; });
  });
}
next();
