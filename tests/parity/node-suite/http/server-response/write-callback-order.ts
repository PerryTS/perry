// The callback of an empty write and that of an end() with nothing left to send
// wait for the callbacks ahead of them, also behind a chunk the socket has not
// taken.
import http from "node:http";
import net from "node:net";

const big = Buffer.alloc(8 * 1024 * 1024, 97);
const log: string[] = [];
const cases: Record<string, (response: any) => void> = {
  end: (r) => (r.write(big, () => log.push("big")), r.end(() => log.push("end"))),
  "empty write": (r) => {
    r.write(big, () => log.push("big"));
    r.write("", () => log.push("empty"));
    r.end(() => log.push("end"));
  },
  "last chunk": (r) => {
    r.write(big.subarray(1), () => log.push("big"));
    r.end("z", () => log.push("end"));
  },
};
const server = http.createServer((q, r) => {
  r.writeHead(200, { "Content-Length": big.length });
  r.on("finish", () => log.push("finish"));
  cases[decodeURIComponent(q.url!.slice(1))]!(r);
});
await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
const { port } = server.address() as any;
for (const name of Object.keys(cases)) {
  log.length = 0;
  await new Promise<void>((done) => {
    const socket = net.connect(port, "127.0.0.1", () => {
      socket.pause();
      socket.write(`GET /${encodeURIComponent(name)} HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n`);
      setTimeout(() => (log.push("reading"), socket.resume()), 100);
    });
    socket.on("data", () => {});
    socket.on("close", () => done());
  });
  console.log(name, log.join(", "));
}
server.close();

const quick: Record<string, (response: any) => void> = {
  end: (r) => (r.write("x", () => log.push("write")), r.end(() => log.push("end"))),
  "empty write": (r) => {
    r.write("x", () => log.push("write"));
    r.write("", () => log.push("empty"));
    r.end(() => log.push("end"));
  },
  "only empty": (r) => {
    r.flushHeaders();
    r.write("", () => log.push("empty"));
    r.write("x", () => log.push("write"));
    r.write("", () => log.push("empty again"));
    r.end(() => log.push("end"));
  },
  "end in it": (r) => r.write("x", () => (log.push("write"), r.end(() => log.push("end")))),
  "two ticks": (r) => {
    r.write("x", () => log.push("write"));
    process.nextTick(() => r.end(() => log.push("end")));
  },
};
const other = http.createServer((q, r) => {
  r.setHeader("Content-Length", 1);
  r.on("finish", () => log.push("finish"));
  quick[decodeURIComponent(q.url!.slice(1))]!(r);
});
await new Promise<void>((done) => other.listen(0, "127.0.0.1", done));
const agent = new http.Agent({ keepAlive: true });
for (const method of ["GET", "HEAD"]) {
  for (const name of Object.keys(quick)) {
    log.length = 0;
    const options = { port: (other.address() as any).port, host: "127.0.0.1", agent, method, path: `/${encodeURIComponent(name)}` };
    await new Promise<void>((done) => {
      http.request(options, (response) => response.resume().on("end", () => done())).end();
    });
    await new Promise((done) => setTimeout(done, 20));
    console.log(method, name, log.join(", "));
  }
}
agent.destroy();
other.close();
