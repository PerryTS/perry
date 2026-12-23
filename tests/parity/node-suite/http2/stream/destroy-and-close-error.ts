import http2 from "node:http2";

// `destroy(error)` and `close(code)` emit `'error'` after the current code,
// once, then `'close'`. Without a listener it is an uncaught exception, unless
// a `'request'` listener shares the stream.
type Log = (...args: any[]) => void;
const cases: Record<string, (stream: any, log: Log) => void> = {
  "/destroy": (stream, log) => {
    stream.destroy(new Error("bad"));
    stream.destroy(new Error("again"));
    log("destroyed", stream.destroyed);
  },
  "/destroy-late-listener": (stream, log) => {
    const removed = () => log("a removed listener ran");
    stream.once("error", removed);
    stream.destroy(new Error("bad"));
    stream.off("error", removed);
    stream.on("error", (error: any) => log("late", error.message));
  },
  "/destroy-plain": (stream) => stream.destroy(),
  "/close-internal": (stream, log) => {
    stream.close(2);
    stream.close(3);
    log("closed", stream.closed, stream.rstCode);
  },
  "/close-calm": (stream) => stream.close(11),
  "/close-unknown": (stream) => stream.close(99),
  "/close-cancel": (stream) => stream.close(8),
  "/close-then-destroy": (stream) => {
    stream.close(2);
    stream.destroy(new Error("bad"));
  },
  "/close-then-destroy-plain": (stream) => {
    stream.close(2);
    stream.destroy();
  },
  "/end-then-close": (stream) => {
    stream.respond();
    stream.end("x");
    stream.close(2);
  },
  "/write-after-destroy": (stream, log) => {
    stream.destroy();
    let code = "none";
    log("write", stream.write("x", (error: any) => (code = error.code)));
    setTimeout(() => log("callback", code), 30);
  },
  "/write-after-end": (stream) => {
    stream.respond();
    stream.end("x");
    stream.write("y");
    stream.write("z");
  },
};
const unhandled = ["/unhandled-destroy", "/unhandled-close"];

let print: Log = () => {};
process.on("uncaughtException", (error: any) => print("uncaught", error.code, error.message));

const run = (server: http2.Http2Server, name: string, paths: string[]) =>
  new Promise<void>((done) => {
    server.on("stream", (stream: any, headers: any) => {
      const path = headers[":path"];
      const lines: string[] = [];
      print = (...args) => lines.push(args.join(" "));
      const log = print;
      if (!unhandled.includes(path)) stream.on("error", (e: any) => log("error", e.code, e.message));
      stream.on("close", () => log("close", stream.rstCode));
      if (path === "/unhandled-destroy") stream.destroy(new Error("bad"));
      else if (path === "/unhandled-close") stream.close(2);
      else cases[path](stream, log);
      log("returned");
      setTimeout(() => console.log(name + path + "\n  " + lines.join("\n  ")), 60);
    });
    server.listen(0, "127.0.0.1", async () => {
      const client = http2.connect("http://127.0.0.1:" + (server.address() as any).port);
      for (const path of paths) {
        const request = client.request({ ":path": path });
        request.on("error", () => {});
        request.end();
        await new Promise((next) => setTimeout(next, 150));
      }
      client.destroy();
      done();
    });
  });

await run(http2.createServer(), "stream ", [...Object.keys(cases), ...unhandled]);
await run(http2.createServer(() => {}), "shared ", unhandled);
process.exit(0);
