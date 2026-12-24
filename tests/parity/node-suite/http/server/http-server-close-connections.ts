// server.close() ends idle keep-alive connections: their close listeners run and change program state.
import * as http from "node:http";
import * as net from "node:net";
class State { v: any = 1; n = 4; }
const st = new State();
const log: string[] = [];
const server = http.createServer((req, res) => { res.end("ok"); });
server.on("connection", (s: any) => { s.on("close", () => { st.v = "closed"; st.n = 2; log.push("socket close"); }); });
server.listen(0, "127.0.0.1", () => {
  const c = net.connect((server.address() as any).port, "127.0.0.1");
  c.on("error", () => {});
  c.write("GET / HTTP/1.1\r\nHost: x\r\nConnection: keep-alive\r\n\r\n");
  c.once("data", () => {
    setTimeout(() => {
      console.log("before", typeof st.v, st.n + 1);
      server.close((e: any) => { log.push("server closed " + (e === undefined)); });
    }, 50);
  });
  c.on("close", () => { setTimeout(() => {
    console.log("after", typeof st.v, st.v, st.n + 1, log.sort().join("|"));
    server.close((e: any) => { console.log("again", e.code, e.name, typeof e.errno, typeof e.syscall); });
  }, 50); });
});
