// The emitter members of the compat request and response, and their stream.
import * as http2 from "node:http2";

const members = ["once", "off", "removeListener", "removeAllListeners", "listenerCount", "prependListener",
  "prependOnceListener", "listeners", "rawListeners", "eventNames", "emit", "setMaxListeners"];
const missing = (object: any) => members.filter((member) => typeof object[member] !== "function").join() || "all";

const server = http2.createServer((req, res) => {
  console.log(missing(req), missing(res));
  console.log(typeof req.stream, req.stream === res.stream, req.stream === req.stream, req.stream.id, req.stream.headersSent);
  const order: string[] = [];
  const removed = () => order.push("removed");
  res.on("finish", () => order.push("on"));
  res.once("finish", () => order.push("once"));
  res.prependOnceListener("finish", () => order.push("prepended once"));
  res.prependListener("finish", () => order.push("prepended"));
  res.on("finish", removed).removeListener("finish", removed);
  res.on("close", removed);
  res.removeAllListeners("close");
  console.log(res.listenerCount("finish"), req.listenerCount("data"));
  req.stream.on("close", () => console.log("stream close", order.join()));
  let body = "";
  req.once("data", (chunk) => { body += chunk; });
  req.on("end", () => {
    console.log("body", body);
    res.setHeader("set-cookie", ["a=1", "b=2"]);
    res.writeHead(201);
    res.end("ok");
  });
});
server.listen(0, "127.0.0.1", () => {
  const client = http2.connect(`http://127.0.0.1:${(server.address() as any).port}`);
  const req = client.request({ ":method": "POST", ":path": "/" });
  let head: any;
  req.on("response", (headers) => { head = headers; });
  req.resume();
  req.on("close", () => setTimeout(() => {
    console.log(head[":status"], head["set-cookie"]);
    client.close();
    server.close();
  }, 20));
  req.end("hello");
});
