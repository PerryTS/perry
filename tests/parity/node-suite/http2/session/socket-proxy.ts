import http2 from "node:http2";
import net from "node:net";

// `session.socket` is a live proxy: some members are those of the session, some
// are refused, and the others are those of the connection as it is now.
const attempt = (what: () => unknown) => {
  try {
    return String(what());
  } catch (error: any) {
    return `${error.name} ${error.code}`;
  }
};
const members = ["emit", "end", "pause", "read", "resume", "write", "setEncoding", "setKeepAlive", "setNoDelay"];

function show(who: string, socket: any) {
  for (const name of members) console.log(who, name, attempt(() => socket[name]), attempt(() => (socket[name] = 1)));
  for (const name of ["destroy", "setTimeout", "ref", "unref"]) console.log(who, name, typeof socket[name]);
  console.log(who, socket.destroyed, socket.connecting, socket.remoteAddress, typeof socket.remotePort, socket.nothing);
  socket.foo = 1;
  console.log(who, socket.foo, "foo" in socket, typeof socket, socket instanceof net.Socket, Object.getPrototypeOf(socket) === net.Socket.prototype);
}

async function run(how: "show" | "proxy" | "connection" | "error") {
  const lines: string[] = [];
  // The client and the server run in one process: their order is not fixed.
  const ofClient: string[] = [];
  const log = (...args: unknown[]) => (String(args[0]).startsWith("client") ? ofClient : lines).push(args.join(" "));
  const server: any = http2.createServer();
  let connection: any;
  server.on("connection", (socket: any) => (connection = socket));
  let over: () => void;
  const closed = new Promise<void>((done) => (over = done));
  server.on("session", (session: any) => {
    log("same", session.socket === session.socket, session.socket === connection);
    session.on("error", (error: any) => log("session error", error.message));
    session.on("close", () => {
      log("session close", session.closed, session.destroyed, session.socket);
      over();
    });
  });
  server.on("stream", (stream: any) => {
    stream.respond();
    stream.write("x");
    stream.on("aborted", () => log("aborted"));
    stream.on("error", (error: any) => log("stream error", error.message));
    stream.on("close", () => log("stream close", stream.rstCode, stream.closed, stream.destroyed, stream.aborted));
    setTimeout(() => {
      const session = stream.session;
      if (how === "show") {
        show("server", session.socket);
        session.destroy();
      } else if (how === "connection") connection.destroy();
      else log("returned", session.socket.destroy(how === "error" ? new Error("why") : undefined));
      log("now", stream.rstCode, stream.closed, stream.destroyed, session.closed, session.destroyed);
    }, 50);
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", () => done()));
  const client: any = http2.connect(`http://127.0.0.1:${server.address().port}`);
  client.on("error", () => {});
  const before = client.socket;
  client.on("connect", () => {
    log("client same", client.socket === before, before.connecting);
    if (how === "show") show("client", client.socket);
  });
  const request = client.request({ ":path": "/" });
  request.on("error", () => {});
  request.resume();
  await Promise.all([closed, new Promise<void>((done) => client.on("close", () => done()))]);
  log("client", client.socket);
  await new Promise<void>((done) => server.close(() => done()));
  console.log(`${how}:\n${[...lines, ...ofClient].join("\n")}`);
}

for (const how of ["show", "proxy", "connection", "error"] as const) await run(how);
