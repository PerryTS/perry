import http from "node:http";
import net from "node:net";

// At `maxRequestsPerSocket` the response says `Connection: close` and the
// socket stays open. A request past the limit gets 503 and `dropRequest`.
process.on("uncaughtException", (error: any) => console.log("caught", error.message));

const get = (path: string, headers = "") => `GET ${path} HTTP/1.1\r\nHost: a\r\n${headers}\r\n`;

function run(
  label: string,
  limit: any,
  chunks: string[],
  onDrop: any = undefined,
  keepAliveTimeout = 5000,
): Promise<void> {
  return new Promise((done) => {
    const server: any = http.createServer((req, res) => {
      console.log("request", req.url);
      if (req.url === "/slow") setTimeout(() => res.end("slow"), 20);
      else res.end("ok");
    });
    server.maxRequestsPerSocket = limit;
    server.keepAliveTimeout = keepAliveTimeout;
    server.on("dropRequest", function (this: any, req: any, socket: any) {
      console.log("dropRequest", req.url, req.socket === socket, this === server);
      onDrop?.();
    });
    server.listen(0, () => {
      let got = "";
      const socket = net.connect(server.address().port, "127.0.0.1");
      socket.on("data", (chunk) => (got += chunk));
      socket.on("close", () => (got += "\r\nclosed"));
      socket.on("error", () => {});
      chunks.forEach((chunk, i) => setTimeout(() => socket.write(chunk), i * 60));
      setTimeout(
        () => {
          const lines = got.split("\r\n").filter((line) => !/^(Date|Content-Length):/.test(line));
          console.log(label, JSON.stringify(lines));
          socket.destroy();
          server.close(() => done());
          server.closeAllConnections();
        },
        chunks.length * 60 + 100,
      );
    });
  });
}

const three = [get("/1"), get("/2"), get("/3")];
await run("two", 2, three);
await run("pipelined", 1, [get("/1") + get("/2") + get("/3")]);
await run("slow", 1, [get("/slow") + get("/2")]);
await run("fraction", 1.5, three);
// Only a number is a limit, but the header advertises what converts to one.
await run("string", "2", three);
await run("object", { valueOf: () => 1 }, three);
// Without a `Keep-Alive` header nothing converts the value.
const unconvertible = {
  valueOf() {
    throw new Error("in valueOf");
  },
};
await run("unconvertible", unconvertible, three, undefined, 0);
await run("negative", -1, three);
await run("infinity", Infinity, three);
await run("client closes", 3, [get("/1", "Connection: close\r\n")]);
const post = "POST /2 HTTP/1.1\r\nHost: a\r\nExpect: 100-continue\r\nContent-Length: 5\r\n\r\n";
await run("body", 1, [get("/1"), post + "hello" + get("/3")]);
await run("listener throws", 1, [get("/1"), get("/2"), get("/3")], () => {
  throw new Error("in dropRequest");
});
