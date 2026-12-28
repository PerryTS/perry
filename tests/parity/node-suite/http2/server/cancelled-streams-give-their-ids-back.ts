// A server that holds none of its cancelled streams outlives the clients that
// cancel them, each below the limit of one connection.
import http2 from "node:http2";
import { spawn } from "node:child_process";

const client = `
const http2 = require("node:http2");
const origin = "http://127.0.0.1:" + process.argv[1];
const connection = () => new Promise((done) => {
  const session = http2.connect(origin);
  session.on("error", () => {});
  session.on("close", done);
  let made = 0;
  const batch = () => {
    if (session.destroyed) return;
    if (made === 990) return session.close();
    made += 90;
    const streams = Array.from({ length: 90 }, () => session.request({ ":path": "/cancel" }));
    const closed = streams.map((stream) => new Promise((next) => {
      stream.on("error", () => {});
      stream.on("close", next);
    }));
    session.ping(() => {
      for (const stream of streams) stream.close(http2.constants.NGHTTP2_CANCEL);
      Promise.all(closed).then(batch);
    });
  };
  batch();
});
(async () => {
  let left = 300;
  await Promise.all(Array.from({ length: 8 }, async () => { while (left-- > 0) await connection(); }));
  const session = http2.connect(origin);
  let body = "";
  const fail = (error) => { console.log("client", error.code); process.exit(); };
  session.on("error", fail);
  const stream = session.request({ ":path": "/ok" });
  stream.on("error", fail);
  stream.on("data", (chunk) => body += chunk);
  stream.on("close", () => { console.log("answer", body); session.close(); });
})();
`;

const server = http2.createServer();
server.on("stream", (stream: any, headers: any) => {
  stream.on("error", () => {});
  if (headers[":path"] !== "/ok") return;
  stream.respond({ ":status": 200 });
  stream.end("alive");
});
server.listen(0, "127.0.0.1", () => {
  const child = spawn("node", ["-e", client, String((server.address() as any).port)]);
  child.stdout.on("data", (chunk: any) => process.stdout.write(String(chunk)));
  child.on("close", () => server.close());
});

