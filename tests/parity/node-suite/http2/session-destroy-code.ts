// `session.destroy([error[, code]])` gives its streams the error and the code,
// tells the peer with a GOAWAY, and emits `'error'` before `'close'`.
import http2 from "node:http2";

const server = http2.createServer();
let act: (stream: any) => void = () => {};
// Each side has an order; the two sides have none between them.
let sides: Record<string, string[]>;
// CANCEL when the socket ends before the GOAWAY of a session without a code.
const codeOf = (stream: any) => stream.rstCode === 8 ? 0 : stream.rstCode;
const log = (side: string, ...parts: unknown[]) => sides[side].push(parts.join(" "));
server.on("sessionError", (error: any, session: any) =>
  log("server", "sessionError", error.code, error.message, typeof session.destroy));
server.on("session", (session: any) => {
  session.on("goaway", (code: number) => log("server", "server goaway", code));
  session.on("close", () => log("server", "server session close", session.destroyed));
});
server.on("stream", (stream: any) => {
  stream.on("error", (error: any) => log("server", "stream error", error.code ?? error.message));
  stream.on("close", () => log("server", "stream close", codeOf(stream)));
  act(stream);
});

const run = (name: string, ofServer: (stream: any) => void, ofClient?: (session: any) => void) =>
  new Promise<void>((done) => {
    sides = { server: [], client: [] };
    act = ofServer;
    const session: any = http2.connect(`http://127.0.0.1:${(server.address() as any).port}`);
    session.on("goaway", (code: number, last: number) => log("client", "client goaway", code, last));
    session.on("error", (error: any) => log("client", "client error", error.code, error.message));
    session.on("close", () => {
      log("client", "client close", session.destroyed);
      setTimeout(() => {
        for (const side of ["server", "client"]) console.log(name, "|", sides[side].join("; "));
        done();
      }, 30);
    });
    const request = session.request({ ":path": "/" });
    request.on("error", (error: any) => log("client", "request error", error.code ?? error.message));
    request.on("close", () => log("client", "request close", codeOf(request)));
    request.resume();
    request.end();
    if (ofClient) setTimeout(() => ofClient(session), 30);
  });

server.listen(0, "127.0.0.1", async () => {
  await run("server, an error", (stream) => {
    stream.respond();
    stream.session.destroy(new Error("mine"));
  });
  await run("server, an error and a code", (stream) => {
    stream.respond();
    stream.session.destroy(new Error("mine"), 5);
  });
  await run("server, a code", (stream) => {
    stream.respond();
    stream.session.destroy(7);
  });
  await run("server, nothing", (stream) => {
    stream.respond();
    stream.session.destroy();
  });
  await run("server, goaway", (stream) => {
    stream.respond();
    stream.session.goaway(2);
  });
  await run("server, an error and no code", (stream) => {
    stream.respond();
    stream.session.destroy(new Error("mine"), 0);
  });
  await run("client, an error and no code", (stream) => stream.respond(), (session) =>
    session.destroy(new Error("mine"), 0));
  await run("client, a code", (stream) => stream.respond(), (session) => session.destroy(3));
  await run("client, an error", (stream) => stream.respond(), (session) =>
    session.destroy(new Error("mine")));
  // `undefined` is the default of `error` and drops the code; `null` does not.
  for (const args of [[undefined, 0], [undefined, 4], [null, 0], [null, 4], [0], [4]]) {
    const given = args.map(String).join(" and ");
    await run("server, " + given, (stream) => {
      stream.respond();
      stream.session.destroy(...args);
    });
    await run("client, " + given, (stream) => stream.respond(), (session) => session.destroy(...args));
  }
  server.close();
});
