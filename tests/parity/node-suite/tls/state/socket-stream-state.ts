// The stream state of a TLS socket, on either side, at each step of its life.
import { readFileSync } from "node:fs";
import tls from "node:tls";

const key = readFileSync(new URL("../fixtures/localhost-key.pem", import.meta.url));
const cert = readFileSync(new URL("../fixtures/localhost-cert.pem", import.meta.url));
const createServer = (options: any, handler: any): any => tls.createServer({ key, cert, ...options }, handler);
const connect = (port: number, connected: () => void) =>
  tls.connect({ port, host: "127.0.0.1", rejectUnauthorized: false, allowHalfOpen: true } as any, connected);

const fields = ["readable", "writable", "destroyed", "closed", "errored", "readableEnded", "writableEnded", "writableFinished", "readableAborted", "readableDidRead", "readableFlowing", "readableObjectMode", "writableObjectMode", "readableHighWaterMark", "writableHighWaterMark", "readableLength", "writableCorked", "writableNeedDrain", "readableEncoding", "pending", "connecting", "readyState", "bytesRead", "bytesWritten"];
const steps = new Map<string, string>();
/** Each side at each step, what changed since its step before. */
const seen: Record<string, Record<string, unknown>> = {};
function note(side: string, step: string, socket: any) {
  const before = (seen[side] ??= {});
  const changes: string[] = [];
  for (const field of fields) {
    const value = socket[field] instanceof Error ? socket[field].code : socket[field];
    if (value !== before[field]) changes.push(field + "=" + value);
    before[field] = value;
  }
  steps.set(side + " " + step, changes.join(" "));
}
function show(title: string) {
  console.log("== " + title);
  for (const step of [...steps.keys()].sort()) console.log(step + ": " + steps.get(step));
  steps.clear();
  for (const side of Object.keys(seen)) delete seen[side];
}
const listen = (server: any) =>
  new Promise<number>((resolve) => server.listen(0, "127.0.0.1", () => resolve(server.address().port)));

await new Promise<void>(async (done) => {
  let open = 2;
  const closed = () => {
    if (--open === 0) server.close(() => done());
  };
  const server = createServer({ allowHalfOpen: true }, (socket: any) => {
    note("server", "1 connection", socket);
    socket.on("data", () => {
      note("server", "2 data", socket);
      socket.write("reply");
      note("server", "3 written", socket);
    });
    socket.on("end", () => {
      note("server", "4 end", socket);
      socket.end("bye");
      note("server", "5 ended", socket);
    });
    socket.on("finish", () => note("server", "6 finish", socket));
    socket.on("close", () => {
      note("server", "7 close", socket);
      setTimeout(() => {
        note("server", "8 later", socket);
        closed();
      }, 20);
    });
  });
  const client: any = connect(await listen(server), () => {
    note("client", "2 connected", client);
    client.write("hey");
  });
  note("client", "1 new", client);
  client.once("data", () => {
    note("client", "3 data", client);
    client.end();
    note("client", "4 ended", client);
  });
  client.on("close", () => {
    note("client", "5 close", client);
    closed();
  });
});
show("both sides end");

await new Promise<void>(async (done) => {
  const server = createServer({}, (socket: any) => {
    socket.on("error", (error: any) => note("server", "4 error " + error.code, socket));
    socket.on("close", () => {
      note("server", "5 close", socket);
      server.close(() => done());
    });
    socket.on("data", () => {
      socket.end("x");
      note("server", "1 ended", socket);
      socket.write("late", (error: any) => note("server", "3 refused " + error.code, socket));
      note("server", "2 late write", socket);
    });
  });
  const client: any = connect(await listen(server), () => client.write("a"));
  client.on("error", () => {});
  client.resume();
});
show("write after end");
