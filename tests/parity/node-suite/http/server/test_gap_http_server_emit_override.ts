// S5: the server emits each request through its own (program) emit.
import * as http from "node:http";
const server: any = http.createServer((req: any, res: any) => { res.end("x"); });
const orig = server.emit;
server.emit = function (this: any, event: any, ...args: any[]) {
  if (event === "request") console.log("emit", event, typeof args[0].url, args[1].req === args[0]);
  return orig.call(this, event, ...args);
};
server.listen(0, "127.0.0.1", () => {
  const port = server.address().port;
  http.get({ host: "127.0.0.1", port, path: "/e" }, (r: any) => {
    r.resume();
    r.on("end", () => { console.log("client", r.statusCode); server.close(); });
  });
});
