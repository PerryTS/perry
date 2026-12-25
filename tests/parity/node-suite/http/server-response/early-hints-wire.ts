// `writeEarlyHints()` sends a 103 ahead of the head of the response.
import http from "node:http";
import net from "node:net";

const link = "</a.css>; rel=preload";
const server = http.createServer((_, response: any) => {
  const hint = (name: string, hints: any) => {
    try {
      console.log(name, response.writeEarlyHints(hints, (error: any) => console.log(name, "written", error)));
    } catch (error: any) {
      console.log(name, error.code, error.message);
    }
  };
  hint("nothing", {});
  hint("null", { link: null, "x-a": "\n" });
  hint("no links", { link: [] });
  hint("one", { link });
  hint("more", { link: [link, "</b.js>; rel=preload"], "X-Trace": "1", n: 5, list: ["a", "b"] });
  hint("bad link", { link: "a.css" });
  hint("bad name", { link, "a b": "1" });
  hint("bad value", { link, ab: "1\r\nx: y" });
  hint("array", []);
  hint("latin1", { link, "x-l": "caf\u00e9" });
  hint("latin1 only", { link, "x-l": "\u4f60" });
  setTimeout(() => {
    response.writeHead(200);
    hint("after the head", { link });
    response.write("x");
    hint("late", { link });
    response.end();
  }, 20);
});
server.listen(0, "127.0.0.1", () => {
  const socket = net.connect((server.address() as any).port, "127.0.0.1");
  let text = "";
  socket.on("data", (chunk) => text += chunk.toString("latin1"));
  socket.on("end", () => {
    console.log(text.replace(/Date: .*\r\n/, ""));
    server.close();
  });
  socket.write("GET / HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n");
});
