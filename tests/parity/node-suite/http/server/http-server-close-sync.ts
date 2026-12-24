// server.close() tears idle connections down, but no listener runs before it returns.
import * as http from "node:http";
import * as net from "node:net";
class State { v: any = 1; n = 4; }
const st = new State();
const server = http.createServer((req, res) => {
  req.on("close", () => { st.v = "req"; st.n++; });
  res.on("close", () => { st.v = "res"; st.n++; });
  res.end("ok");
});
server.on("connection", (s: any) => {
  for (const e of ["end", "close", "error"]) s.on(e, () => { st.v = "socket"; st.n = 0.5; });
});
server.on("close", () => { st.v = "server"; st.n += 1000; });
server.listen(0, "127.0.0.1", () => {
  const c = net.connect((server.address() as any).port, "127.0.0.1");
  c.on("error", () => {});
  c.write("GET / HTTP/1.1\r\nHost: x\r\nConnection: keep-alive\r\n\r\n");
  c.once("data", () => setTimeout(() => {
    st.v = 7; st.n = 1;
    const back = server.close();
    console.log("sync", back === server, typeof st.v, st.v + 1, st.n + 1);
  }, 50));
  c.on("close", () => setTimeout(() => console.log("later", typeof st.v, st.n === 0.5 || st.n % 1 === 0.5), 50));
});
